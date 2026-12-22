#include "recorder.h"

#include <Arduino.h>
#include <esp_adc/adc_continuous.h>
#include <esp_heap_caps.h>
#include <SD.h>
#include <freertos/queue.h>
#include <freertos/stream_buffer.h>

#include <atomic>
#include <cmath>

#include "config.h"
#include "settings.h"
#include "storage.h"

namespace recorder {
namespace {

constexpr uint32_t ADC_FRAME_BYTES = 1024;  // 256 conversions = 4 ms at 64 kHz
constexpr uint32_t ADC_POOL_BYTES = 16384;
constexpr uint32_t OUT_MAX_SAMPLES =
    ADC_FRAME_BYTES / SOC_ADC_DIGI_RESULT_BYTES / ADC_OVERSAMPLE + 1;

adc_continuous_handle_t g_adc = nullptr;
StreamBufferHandle_t g_stream = nullptr;
StaticStreamBuffer_t g_streamStruct;
TaskHandle_t g_samplerTask = nullptr, g_writerTask = nullptr;
SemaphoreHandle_t g_samplerIdle = nullptr, g_writerIdle = nullptr;
uint8_t* g_writeBuf = nullptr;

File g_file;
char g_markPath[20];
QueueHandle_t g_marks = nullptr;  // bookmark times in seconds (float)
uint16_t g_markCount = 0;
uint32_t g_maxDataBytes = 0;
float g_digitalGain = DIGITAL_GAIN;
bool g_recording = false;
std::atomic<bool> g_run{false};           // sampler keeps sampling while true
std::atomic<bool> g_samplerDone{false};   // sampler stopped, writer may drain and exit
std::atomic<bool> g_writeError{false};
std::atomic<bool> g_cardFull{false};
std::atomic<uint32_t> g_sentSamples{0};  // samples queued for the file = its timeline
std::atomic<uint32_t> g_dataBytes{0};
std::atomic<uint32_t> g_dropped{0};
std::atomic<uint32_t> g_produced{0};
uint32_t g_startMs = 0;
std::atomic<int> g_peak{0};  // loudest sample since takePeak(), for the screen's meter

// ---- DSP: FIR low pass + decimate -> one-pole high pass -> bass shelf ->
// gain -> soft limit
//
// The decimator used to be a plain 4-sample average, which lets ADC hiss
// between 8 and 32 kHz fold down into the audio and makes it sound thin and
// harsh. A windowed-sinc low pass (cut at 7 kHz) removes it before decimating.
constexpr int FIR_TAPS = 48;
constexpr float FIR_CUTOFF_HZ = 7000.0f;
constexpr float BASS_SHELF_HZ = 220.0f;

struct Dsp {
  float a = 0;
  float prevX = 0, prevY = 0;
  bool primed = false;
  float fir[FIR_TAPS];
  float ring[FIR_TAPS];
  uint8_t pos = 0, phase = 0;
  // low shelf biquad (RBJ cookbook), transposed direct form II
  float b0 = 1, b1 = 0, b2 = 0, a1 = 0, a2 = 0, z1 = 0, z2 = 0;

  void designFir() {
    const float fs = float(SAMPLE_RATE_HZ * ADC_OVERSAMPLE);
    const float fc = FIR_CUTOFF_HZ / fs;
    float sum = 0;
    for (int i = 0; i < FIR_TAPS; i++) {
      float m = i - (FIR_TAPS - 1) / 2.0f;
      float sinc = m == 0 ? 2 * fc : sinf(2 * float(M_PI) * fc * m) / (float(M_PI) * m);
      float w = 0.42f - 0.5f * cosf(2 * float(M_PI) * i / (FIR_TAPS - 1)) +
                0.08f * cosf(4 * float(M_PI) * i / (FIR_TAPS - 1));  // Blackman
      fir[i] = sinc * w;
      sum += fir[i];
    }
    for (float& c : fir) c /= sum;  // unity gain at DC
  }

  void designShelf(float gainDb) {
    if (gainDb <= 0) {
      b0 = 1, b1 = b2 = a1 = a2 = 0;
      return;
    }
    const float A = powf(10.0f, gainDb / 40.0f);
    const float w0 = 2 * float(M_PI) * BASS_SHELF_HZ / SAMPLE_RATE_HZ;
    const float cw = cosf(w0), sw = sinf(w0);
    const float alpha = sw / 2 * sqrtf(2.0f);  // shelf slope S = 1
    const float sA = 2 * sqrtf(A) * alpha;
    const float a0 = (A + 1) + (A - 1) * cw + sA;
    b0 = A * ((A + 1) - (A - 1) * cw + sA) / a0;
    b1 = 2 * A * ((A - 1) - (A + 1) * cw) / a0;
    b2 = A * ((A + 1) - (A - 1) * cw - sA) / a0;
    a1 = -2 * ((A - 1) + (A + 1) * cw) / a0;
    a2 = ((A + 1) + (A - 1) * cw - sA) / a0;
  }

  void reset() {
    float dt = 1.0f / SAMPLE_RATE_HZ;
    float rc = 1.0f / (2.0f * float(M_PI) * HPF_CUTOFF_HZ);
    a = rc / (rc + dt);
    primed = false;
    designFir();
    designShelf(float(settings::get().bassBoostDb));
    z1 = z2 = 0;
    pos = phase = 0;
    for (float& r : ring) r = -1;  // filled with the first sample
  }

  // Takes one ADC sample; returns true and sets `x` every ADC_OVERSAMPLE-th.
  bool decimate(float in, float& x) {
    if (ring[0] < 0)
      for (float& r : ring) r = in;
    ring[pos] = in;
    pos = (pos + 1) % FIR_TAPS;
    if (++phase < ADC_OVERSAMPLE) return false;
    phase = 0;
    float y = 0;
    int k = pos;
    for (int i = 0; i < FIR_TAPS; i++) {
      y += fir[i] * ring[k];
      if (++k == FIR_TAPS) k = 0;
    }
    x = y;
    return true;
  }

  int16_t process(float x) {
    if (!primed) {  // start the filter at the current DC level: no thump
      prevX = x;
      prevY = 0;
      primed = true;
    }
    float y = a * (prevY + x - prevX);
    prevX = x;
    prevY = y;

    float s = b0 * y + z1;  // bass shelf
    z1 = b1 * y - a1 * s + z2;
    z2 = b2 * y - a2 * s;
    y = s;

    y *= g_digitalGain;
    float mag = fabsf(y);
    if (mag > LIMITER_KNEE) {
      // Compress the excess so the output approaches but never hits 32767.
      const float room = 32767.0f - LIMITER_KNEE;
      float over = mag - LIMITER_KNEE;
      mag = LIMITER_KNEE + over / (1.0f + over / room);
      y = copysignf(mag, y);
    }
    return int16_t(lrintf(y));
  }
} g_dsp;

// Converts one DMA frame into int16 samples. Returns the sample count.
size_t convertFrame(const uint8_t* raw, uint32_t len, int16_t* out) {
  size_t n = 0;
  for (uint32_t i = 0; i + SOC_ADC_DIGI_RESULT_BYTES <= len; i += SOC_ADC_DIGI_RESULT_BYTES) {
    auto* p = reinterpret_cast<const adc_digi_output_data_t*>(raw + i);
    if (p->type2.unit != 0 || p->type2.channel != ADC_CHANNEL_NUM) continue;
    float x;
    // 12-bit samples scaled to 16-bit range; the high pass removes the bias.
    if (!g_dsp.decimate(float(p->type2.data) * 16.0f, x)) continue;
    out[n++] = g_dsp.process(x);
    int mag = abs(int(out[n - 1]));
    if (mag > g_peak) g_peak = mag;
  }
  return n;
}

void samplerTask(void*) {
  static uint8_t raw[ADC_FRAME_BYTES];
  static int16_t out[OUT_MAX_SAMPLES];
  for (;;) {
    ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    g_dsp.reset();
    uint32_t warmup = uint32_t(SAMPLE_RATE_HZ) * ADC_WARMUP_MS / 1000;
    ESP_ERROR_CHECK(adc_continuous_start(g_adc));

    while (g_run) {
      uint32_t got = 0;
      if (adc_continuous_read(g_adc, raw, sizeof raw, &got, 100) != ESP_OK) continue;
      size_t n = convertFrame(raw, got, out);
      g_produced += n;

      const int16_t* src = out;
      if (warmup) {
        size_t skip = n < warmup ? n : warmup;
        warmup -= skip;
        src += skip;
        n -= skip;
      }
      if (!n) continue;

      size_t bytes = n * sizeof(int16_t);
      if (xStreamBufferSpacesAvailable(g_stream) < bytes) {
        g_dropped += n;  // drop the whole block so samples never split
        continue;
      }
      xStreamBufferSend(g_stream, src, bytes, 0);
      g_sentSamples += n;
    }

    adc_continuous_stop(g_adc);
    xSemaphoreGive(g_samplerIdle);
  }
}

// Appends queued bookmarks to the .MRK file, one time in seconds per line.
// The file is opened per batch so a power loss never leaves it unsaved.
void writeMarks() {
  float t;
  if (!uxQueueMessagesWaiting(g_marks)) return;
  File m = SD.open(g_markPath, FILE_APPEND);
  while (xQueueReceive(g_marks, &t, 0) == pdTRUE) {
    if (m) {
      m.printf("%.1f\n", t);
      g_markCount++;
    }
  }
  if (m) m.close();
}

void writerTask(void*) {
  for (;;) {
    ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    uint32_t lastHeader = millis();

    for (;;) {
      bool draining = g_samplerDone;  // read before checking what is available
      size_t avail = xStreamBufferBytesAvailable(g_stream);
      if (avail >= SD_WRITE_CHUNK || (draining && avail)) {
        size_t n = xStreamBufferReceive(g_stream, g_writeBuf, SD_WRITE_CHUNK, 0);
        if (!g_writeError && !g_cardFull) {
          if (g_dataBytes + n > g_maxDataBytes) {
            n = g_maxDataBytes - g_dataBytes;  // fill exactly to the limit
            g_cardFull = true;
          }
          size_t w = g_file.write(g_writeBuf, n);
          g_dataBytes += w;
          if (w != n) g_writeError = true;
        }
      } else if (draining) {
        break;
      } else {
        vTaskDelay(pdMS_TO_TICKS(20));
      }
      writeMarks();

      if (!draining && !g_writeError && !g_cardFull && millis() - lastHeader >= HEADER_UPDATE_MS) {
        if (!storage::writeWavHeader(g_file, g_dataBytes)) g_writeError = true;
        lastHeader = millis();
      }
    }
    xSemaphoreGive(g_writerIdle);
  }
}

}  // namespace

void applyMicGain() {
#ifndef BOARD_V5
  // Mic power and ground share D3/D2 with jumper wires: never drive them.
  pinMode(MIC_GND_PIN, INPUT);
  pinMode(MIC_VDD_PIN, INPUT);
#endif
#if MIC_GAIN_PIN_USABLE
  switch (settings::get().micGainDb) {
    case 50:
      pinMode(MIC_GAIN, OUTPUT);
      digitalWrite(MIC_GAIN, LOW);
      break;
    case 40:
      pinMode(MIC_GAIN, OUTPUT);
      digitalWrite(MIC_GAIN, HIGH);
      break;
    default:  // 60 dB: floating
      pinMode(MIC_GAIN, INPUT);
      break;
  }
#endif
}

bool begin() {
  uint8_t* storageArea = static_cast<uint8_t*>(
      heap_caps_malloc(STREAM_BUF_BYTES + 1, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT));
  g_writeBuf = static_cast<uint8_t*>(
      heap_caps_malloc(SD_WRITE_CHUNK, MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT));
  if (!storageArea || !g_writeBuf) {
    Serial.println("[rec] buffer allocation failed (is PSRAM enabled?)");
    return false;
  }
  g_stream = xStreamBufferCreateStatic(STREAM_BUF_BYTES, 1, storageArea, &g_streamStruct);

  adc_continuous_handle_cfg_t hcfg = {};
  hcfg.max_store_buf_size = ADC_POOL_BYTES;
  hcfg.conv_frame_size = ADC_FRAME_BYTES;
  if (adc_continuous_new_handle(&hcfg, &g_adc) != ESP_OK) {
    Serial.println("[rec] adc handle failed");
    return false;
  }

  adc_digi_pattern_config_t pattern = {};
  pattern.atten = ADC_ATTEN_DB_12;
  pattern.channel = ADC_CHANNEL_NUM;
  pattern.unit = ADC_UNIT_1;
  pattern.bit_width = SOC_ADC_DIGI_MAX_BITWIDTH;

  adc_continuous_config_t cfg = {};
  cfg.pattern_num = 1;
  cfg.adc_pattern = &pattern;
  cfg.sample_freq_hz = SAMPLE_RATE_HZ * ADC_OVERSAMPLE;
  cfg.conv_mode = ADC_CONV_SINGLE_UNIT_1;
  cfg.format = ADC_DIGI_OUTPUT_FORMAT_TYPE2;
  if (adc_continuous_config(g_adc, &cfg) != ESP_OK) {
    Serial.println("[rec] adc config failed");
    return false;
  }

  g_marks = xQueueCreate(MARK_QUEUE_LEN, sizeof(float));
  g_samplerIdle = xSemaphoreCreateBinary();
  g_writerIdle = xSemaphoreCreateBinary();
  // Sampler on core 0 (radios are off, so it is free); writer next to loop().
  xTaskCreatePinnedToCore(samplerTask, "sampler", 4096, nullptr, 6, &g_samplerTask, 0);
  xTaskCreatePinnedToCore(writerTask, "writer", 6144, nullptr, 3, &g_writerTask, 1);
  return true;
}

bool start(File f, const char* path, uint32_t maxDataBytes) {
  if (g_recording || !g_adc) return false;
  g_file = f;
  storage::markPathFor(path, g_markPath, sizeof g_markPath);
  xQueueReset(g_marks);
  g_markCount = 0;
  g_maxDataBytes = maxDataBytes & ~1UL;  // whole 16-bit samples
  g_digitalGain = settings::get().digitalGain;
  g_dataBytes = 0;
  g_dropped = 0;
  g_produced = 0;
  g_sentSamples = 0;
  g_writeError = false;
  g_cardFull = false;
  g_samplerDone = false;
  xStreamBufferReset(g_stream);
  g_startMs = millis();

  g_run = true;
  g_recording = true;
  xTaskNotifyGive(g_writerTask);
  xTaskNotifyGive(g_samplerTask);
  return true;
}

Stats stop() {
  Stats s = {};
  if (!g_recording) return s;

  g_run = false;
  xSemaphoreTake(g_samplerIdle, portMAX_DELAY);
  g_samplerDone = true;
  xSemaphoreTake(g_writerIdle, portMAX_DELAY);

  if (!g_writeError && !storage::writeWavHeader(g_file, g_dataBytes)) g_writeError = true;
  g_file.close();
  writeMarks();  // anything queued after the writer's last pass
  g_recording = false;

  uint32_t ms = millis() - g_startMs;
  s.dataBytes = g_dataBytes;
  s.droppedSamples = g_dropped;
  s.measuredRateHz = ms ? g_produced * 1000.0f / ms : 0;
  s.marks = g_markCount;
  s.writeError = g_writeError;
  s.cardFull = g_cardFull;
  return s;
}

float mark() {
  if (!g_recording) return -1;
  float t = float(g_sentSamples) / SAMPLE_RATE_HZ;
  if (xQueueSend(g_marks, &t, 0) != pdTRUE) return -1;
  return t;
}

float seconds() { return float(g_sentSamples) / SAMPLE_RATE_HZ; }
uint16_t markCount() { return g_markCount; }
int takePeak() { return g_peak.exchange(0); }

bool recording() { return g_recording; }
bool failed() { return g_writeError || g_cardFull; }

}  // namespace recorder
