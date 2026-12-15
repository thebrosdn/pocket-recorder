// All tunable constants for the pocket recorder live here.
// Pin numbers are fixed by the v4 carrier PCB; see docs/BRIEF.md section 3.
#pragma once

#include <stdint.h>

// ---------------------------------------------------------------- pins
#define PIN_REC   1    // D0, REC button to GND, INPUT_PULLUP
#define PIN_PWR   2    // D1, PWR button to GND, RTC capable (deep sleep wake)
// The MAX9814 breakout sits on J5 the opposite way round from the silk
// (GAIN, A/R, OUT, VDD, GND), so on the first board its pins land like this:
//   D2 <- mic GND  (jumper wire to GND added)   never drive this pin
//   D3 <- mic Vdd  (jumper wire to 3V3 added)   never drive this pin
//   D4 <- mic Gain
//   J5 VDD pad <- mic Out: trace to 3V3 cut, wire from there to D5
//   J5 GND pad <- mic AR (so attack/release is the fast 1:500 ratio)
#define MIC_GND_PIN 3  // D2, tied to GND, kept as an input
#define MIC_VDD_PIN 4  // D3, tied to 3V3, kept as an input
#define MIC_OUT   6    // D5 <- mic Out (rework wire) = ADC1 channel 5
#define MIC_GAIN  5    // D4 <- mic Gain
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
// Default only: SETTINGS.TXT on the card (mic_gain = 40 | 50 | 60) overrides it.
#define MIC_GAIN_MODE MIC_GAIN_60DB

// If SD chip select turns out to be GPIO3 it collides with the GAIN pin.
// In that case the firmware never drives GAIN and the gain is fixed at 60 dB.
#define MIC_GAIN_PIN_USABLE (SD_CS != MIC_GAIN)

// ---------------------------------------------------------------- audio
#define SAMPLE_RATE_HZ   16000   // output WAV rate, what Whisper wants
#define ADC_OVERSAMPLE   4       // ADC runs at SAMPLE_RATE_HZ * this; samples are averaged
#define ADC_CHANNEL_NUM  5       // ADC1_CH5 = GPIO6 (D5)
#define HPF_CUTOFF_HZ    30.0f   // one-pole DC-removal high pass
#define DIGITAL_GAIN     1.0f    // default linear gain after the high pass (SETTINGS.TXT: digital_gain)
#define LIMITER_KNEE     24000   // soft limiter starts compressing above this (int16 scale)
#define ADC_WARMUP_MS    150     // discard this much audio after the ADC starts

// Samples move sampler task -> stream buffer (PSRAM) -> writer task -> SD.
#define STREAM_BUF_BYTES  (256 * 1024)  // ~8 s of audio; absorbs slow SD writes
#define SD_WRITE_CHUNK    (16 * 1024)   // writer waits for this much before writing
#define HEADER_UPDATE_MS  5000          // rewrite WAV header + fsync this often

// ---------------------------------------------------------------- UI / power
#define DEBOUNCE_MS          30
#define PWR_HOLD_SLEEP_MS    1500     // hold PWR this long to deep sleep
#define IDLE_TIMEOUT_MIN     5        // default; SETTINGS.TXT idle_sleep_minutes, 0 = never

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

#define USB_RETRY_MS         10000    // USB drive failed to start: retry this often
#define LED_USB_ON_MS        1000     // USB drive: slow 1 s on, 1 s off
#define LED_USB_PERIOD_MS    2000
#define LED_MARK_OFF_MS      150      // bookmark: short flick off while recording
#define LED_REFUSE_ON_MS     80       // button refused: two quick blinks
#define LED_REFUSE_OFF_MS    120

// ---------------------------------------------------------------- storage
// Recording refuses to start, or stops, when the card has less than this free.
#define CARD_RESERVE_BYTES   (8ULL * 1024 * 1024)
// A WAV data chunk is limited to 4 GB; stop well before (about 37 h at 16 kHz).
#define MAX_RECORDING_BYTES  (0xFFFFFFFFUL - 64UL * 1024 * 1024)
#define SETTINGS_PATH        "/SETTINGS.TXT"
#define LOG_PATH             "/SYSTEM.LOG"
#define LOG_OLD_PATH         "/SYSTEM.OLD"
#define LOG_MAX_BYTES        (256UL * 1024)   // SYSTEM.LOG rolls over to SYSTEM.OLD
#define MARK_QUEUE_LEN       32               // bookmarks waiting to be written

// ---------------------------------------------------------------- USB drive
// In the `recorder` build (TinyUSB, ARDUINO_USB_MODE=0) the card appears as a
// USB drive whenever a computer is connected and the recorder is idle.
// SETTINGS.TXT usb_drive = no turns it off. The `recorder_serial` build leaves
// it out entirely and keeps the simpler USB serial/JTAG port.
#define USB_VENDOR           "PocketRc"     // 8 characters max
#define USB_PRODUCT          "Recorder"     // 16 characters max
#define CPU_MHZ_USB          160

// ---------------------------------------------------------------- Wi-Fi sync
// PWR short press while idle turns on the recorder's own access point. The
// phone joins it, gets the captive page, and saves recordings as a ZIP.
#define WIFI_SSID_PREFIX     "PocketRec-"   // + last 4 hex digits of the MAC
#define WIFI_AP_PASSWORD     "pocketrec"    // default; SETTINGS.TXT wifi_password (8-63 characters)
#define WIFI_CHANNEL         6
#define WIFI_IDLE_TIMEOUT_MS (10UL * 60UL * 1000UL)  // off after 10 min without requests
#define CPU_MHZ_WIFI         160
#define WIFI_TX_POWER        WIFI_POWER_11dBm  // phone is close; lower peaks on the LiPo
#define MDNS_HOSTNAME        "pocketrec"    // http://pocketrec.local
// Shown on the recorder's page as the place to import recordings.
#define WEBAPP_URL           ""             // e.g. "https://pocketrec.example.com"

#define SERIAL_BAUD          115200
