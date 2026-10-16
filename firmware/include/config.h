// All tunable constants for the pocket recorder live here.
// Pin numbers are fixed by the v4 carrier PCB; see docs/BRIEF.md section 3.
#pragma once

#include <stdint.h>

// ---------------------------------------------------------------- pins
#define PIN_REC   1    // D0, REC button to GND, INPUT_PULLUP
#define PIN_PWR   2    // D1, PWR button to GND, RTC capable (deep sleep wake)
#define MIC_GAIN  3    // D2, MAX9814 GAIN
#define MIC_AR    4    // D3, MAX9814 A/R, always left floating
#define MIC_OUT   5    // D4, MAX9814 OUT = ADC1 channel 4
#define PIN_LED   44   // D7, status LED, HIGH = on

#define SD_SCK    7    // D8
#define SD_MISO   8    // D9
#define SD_MOSI   9    // D10
#define SD_CS     21   // VERIFY: Seeed docs also mention GPIO3. Run the sd_test env.

#define SD_SPI_HZ 20000000

// ---------------------------------------------------------------- microphone
// MAX9814 maximum gain, selected by how the GAIN pin is driven.
enum MicGain : uint8_t {
  MIC_GAIN_60DB,  // pin floating (INPUT)        -> default, classroom distance
  MIC_GAIN_50DB,  // pin driven LOW
  MIC_GAIN_40DB,  // pin driven HIGH             -> loud close speech
};
#define MIC_GAIN_MODE MIC_GAIN_60DB

// If SD chip select turns out to be GPIO3 it collides with the GAIN pin.
// In that case the firmware never drives GAIN and the gain is fixed at 60 dB.
#define MIC_GAIN_PIN_USABLE (SD_CS != MIC_GAIN)

// ---------------------------------------------------------------- audio
#define SAMPLE_RATE_HZ   16000   // output WAV rate, what Whisper wants
#define ADC_OVERSAMPLE   4       // ADC runs at SAMPLE_RATE_HZ * this; samples are averaged
#define ADC_CHANNEL_NUM  4       // ADC1_CH4 = GPIO5
#define HPF_CUTOFF_HZ    30.0f   // one-pole DC-removal high pass
#define DIGITAL_GAIN     1.0f    // linear gain applied after the high pass
#define LIMITER_KNEE     24000   // soft limiter starts compressing above this (int16 scale)
#define ADC_WARMUP_MS    150     // discard this much audio after the ADC starts

// Samples move sampler task -> stream buffer (PSRAM) -> writer task -> SD.
#define STREAM_BUF_BYTES  (256 * 1024)  // ~8 s of audio; absorbs slow SD writes
#define SD_WRITE_CHUNK    (16 * 1024)   // writer waits for this much before writing
#define HEADER_UPDATE_MS  5000          // rewrite WAV header + fsync this often

// ---------------------------------------------------------------- UI / power
#define DEBOUNCE_MS          30
#define PWR_HOLD_SLEEP_MS    1500     // hold PWR this long to deep sleep
#define IDLE_TIMEOUT_MS      (5UL * 60UL * 1000UL)

#define CPU_MHZ_IDLE         80
#define CPU_MHZ_RECORDING    160

#define LED_BOOT_MS          600      // one long blink at boot
#define LED_IDLE_PERIOD_MS   3000     // idle: one short blink every 3 s
#define LED_IDLE_ON_MS       40
#define LED_ERR_ON_MS        100      // SD error: three fast blinks, repeat
#define LED_ERR_OFF_MS       150
#define LED_ERR_GAP_MS       1000
#define LED_SLEEP_MS         300      // one blink before deep sleep

#define LED_WIFI_PERIOD_MS   2000     // Wi-Fi sync: two short blinks every 2 s
#define LED_WIFI_ON_MS       60
#define LED_WIFI_GAP_MS      140

// ---------------------------------------------------------------- Wi-Fi sync
// PWR short press while idle turns on the recorder's own access point. The
// phone joins it, gets the captive page, and saves recordings as a ZIP.
#define WIFI_SSID_PREFIX     "PocketRec-"   // + last 4 hex digits of the MAC
#define WIFI_AP_PASSWORD     "pocketrec"    // WPA2, 8+ characters. Change this.
#define WIFI_CHANNEL         6
#define WIFI_IDLE_TIMEOUT_MS (10UL * 60UL * 1000UL)  // off after 10 min without requests
#define CPU_MHZ_WIFI         160
#define WIFI_TX_POWER        WIFI_POWER_11dBm  // phone is close; lower peaks on the LiPo
#define MDNS_HOSTNAME        "pocketrec"    // http://pocketrec.local
// Shown on the recorder's page as the place to import recordings.
#define WEBAPP_URL           ""             // e.g. "https://pocketrec.example.com"

#define SERIAL_BAUD          115200
