// Step 3: microphone / ADC check.
// Samples MIC_OUT with the same continuous-ADC settings as the recorder.
// First a 5 s summary (min, max, average, actual sample rate), then a live
// level meter every 250 ms. Speak near the mic and watch the swing grow.
//
// Note: the MAX9814 datasheet puts the output bias at about 1.25 V, so the
// average should land around 1500-1700 raw counts rather than exactly 2048.
#include <Arduino.h>
#include <esp_adc/adc_continuous.h>

#include "config.h"

namespace {

adc_continuous_handle_t adc;
uint8_t raw[1024];

struct Window {
  uint32_t n = 0, min = 4095, max = 0;
  uint64_t sum = 0;
  void add(uint32_t v) {
    n++;
    sum += v;
    if (v < min) min = v;
    if (v > max) max = v;
  }
};

void collect(Window& w, uint32_t ms) {
  uint32_t t0 = millis();
  while (millis() - t0 < ms) {
    uint32_t got = 0;
    if (adc_continuous_read(adc, raw, sizeof raw, &got, 100) != ESP_OK) continue;
    for (uint32_t i = 0; i + SOC_ADC_DIGI_RESULT_BYTES <= got; i += SOC_ADC_DIGI_RESULT_BYTES) {
      auto* p = reinterpret_cast<adc_digi_output_data_t*>(raw + i);
      if (p->type2.unit == 0 && p->type2.channel == ADC_CHANNEL_NUM) w.add(p->type2.data);
    }
  }
}

}  // namespace

void setup() {
  Serial.begin(SERIAL_BAUD);
  delay(3000);
  pinMode(MIC_GND_PIN, INPUT);
  pinMode(MIC_VDD_PIN, INPUT);
  pinMode(MIC_GAIN, INPUT);  // 60 dB

  adc_continuous_handle_cfg_t hcfg = {};
  hcfg.max_store_buf_size = 16384;
  hcfg.conv_frame_size = sizeof raw;
  ESP_ERROR_CHECK(adc_continuous_new_handle(&hcfg, &adc));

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
  ESP_ERROR_CHECK(adc_continuous_config(adc, &cfg));
  ESP_ERROR_CHECK(adc_continuous_start(adc));

  Serial.println("sampling 5 s ...");
  Window w;
  collect(w, 5000);
  Serial.printf("min %u  max %u  avg %.1f  conversions/s %.0f (asked for %u)\n", (unsigned)w.min, (unsigned)w.max,
                double(w.sum) / w.n, w.n / 5.0, SAMPLE_RATE_HZ * ADC_OVERSAMPLE);
  Serial.println("live level (peak-to-peak), talk to the mic:");
}

void loop() {
  Window w;
  collect(w, 250);
  if (!w.n) return;
  uint32_t pp = w.max - w.min;
  char bar[41];
  int len = min<uint32_t>(40, pp * 40 / 4095);
  memset(bar, '#', len);
  bar[len] = 0;
  Serial.printf("avg %4.0f  p-p %4u  %s%s\n", double(w.sum) / w.n, (unsigned)pp, bar,
                (w.min == 0 || w.max == 4095) ? "  CLIPPING" : "");
}
