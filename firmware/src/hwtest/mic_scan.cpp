// Mic wiring check: samples all mic pins (D2, D3, D4, D5) at once and
// prints the sound level on each, so a mic whose pins landed on the wrong
// pads still shows up. All pins stay plain inputs (60 dB gain, default
// attack/release), so nothing is driven whatever the wiring.
//
// Clap near the mic: the pin whose p-p jumps is where the mic's OUT really is.
#include <Arduino.h>
#include <esp_adc/adc_continuous.h>

namespace {

struct Pin {
  const char* name;
  uint8_t gpio;
  adc_channel_t ch;
};
const Pin PINS[] = {{"D2", 3, ADC_CHANNEL_2}, {"D3", 4, ADC_CHANNEL_3}, {"D4", 5, ADC_CHANNEL_4},
                    {"D5", 6, ADC_CHANNEL_5}};
constexpr int N = sizeof PINS / sizeof PINS[0];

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

void collect(Window* w, uint32_t ms) {
  uint32_t t0 = millis();
  while (millis() - t0 < ms) {
    uint32_t got = 0;
    if (adc_continuous_read(adc, raw, sizeof raw, &got, 100) != ESP_OK) continue;
    for (uint32_t i = 0; i + SOC_ADC_DIGI_RESULT_BYTES <= got; i += SOC_ADC_DIGI_RESULT_BYTES) {
      auto* p = reinterpret_cast<adc_digi_output_data_t*>(raw + i);
      if (p->type2.unit != 0) continue;
      for (int k = 0; k < N; k++)
        if (p->type2.channel == PINS[k].ch) w[k].add(p->type2.data);
    }
  }
}

}  // namespace

void setup() {
  Serial.begin(115200);
  for (const Pin& p : PINS) pinMode(p.gpio, INPUT);

  adc_continuous_handle_cfg_t hcfg = {};
  hcfg.max_store_buf_size = 16384;
  hcfg.conv_frame_size = sizeof raw;
  ESP_ERROR_CHECK(adc_continuous_new_handle(&hcfg, &adc));

  adc_digi_pattern_config_t pattern[N] = {};
  for (int k = 0; k < N; k++) {
    pattern[k].atten = ADC_ATTEN_DB_12;
    pattern[k].channel = PINS[k].ch;
    pattern[k].unit = ADC_UNIT_1;
    pattern[k].bit_width = SOC_ADC_DIGI_MAX_BITWIDTH;
  }
  adc_continuous_config_t cfg = {};
  cfg.pattern_num = N;
  cfg.adc_pattern = pattern;
  cfg.sample_freq_hz = 64000;  // 16 kHz per pin
  cfg.conv_mode = ADC_CONV_SINGLE_UNIT_1;
  cfg.format = ADC_DIGI_OUTPUT_FORMAT_TYPE2;
  ESP_ERROR_CHECK(adc_continuous_config(adc, &cfg));
  ESP_ERROR_CHECK(adc_continuous_start(adc));
}

void loop() {
  // Printed continuously (not just once at boot) so a late reader sees it.
  Window w[N];
  collect(w, 500);
  Serial.print("mic scan, clap near the mic |");
  for (int k = 0; k < N; k++) {
    if (!w[k].n) {
      Serial.printf("  %s: no samples |", PINS[k].name);
      continue;
    }
    Serial.printf("  %s avg %4.0f p-p %4u |", PINS[k].name, double(w[k].sum) / w[k].n,
                  (unsigned)(w[k].max - w[k].min));
  }
  Serial.println();
}
