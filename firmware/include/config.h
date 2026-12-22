// All tunable constants for the pocket recorder live here.
// Pin numbers are fixed by the carrier PCB: v4 by default (docs/BRIEF.md
// section 3), v5 when the build defines BOARD_V5.
#pragma once

#include <stdint.h>

// ---------------------------------------------------------------- pins
#ifdef BOARD_V5
// v5 carrier (docs/BUILD_SHEET_v5.md): screen instead of LED, battery divider,
// and the mic powered from a pin so it is off in deep sleep.
#define PIN_REC   1    // D0, REC button to GND, INPUT_PULLUP
#define PIN_PWR   2    // D1, PWR button to GND, RTC capable (deep sleep wake)
#define PIN_VBAT  3    // D2, battery through 1M / 220k; USB power lifts it above 2.6 V
#define MIC_OUT   4    // D3 = ADC1 channel 3
#define OLED_SDA  5    // D4
#define OLED_SCL  6    // D5
#define PIN_MIC_POWER 43  // D6, HIGH = mic on; floats (off) in deep sleep
#define MIC_GAIN  44   // D7
#define PIN_LED   -1   // no LED
#define ADC_CHANNEL_NUM  3    // ADC1_CH3 = GPIO4 (D3)
#define VBAT_DIVIDER     (1220.0f / 220.0f)
// Unplugged the pin stays below 0.8 V, a logic low; plugged in it is a logic
// high, so it can also wake the chip from deep sleep.
#define VBUS_PRESENT_MV  950
#else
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
#define ADC_CHANNEL_NUM  5       // ADC1_CH5 = GPIO6 (D5)
#endif  // BOARD_V5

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
#define ADC_OVERSAMPLE   4       // ADC runs at SAMPLE_RATE_HZ * this; FIR low pass, then decimate
#define HPF_CUTOFF_HZ    30.0f   // one-pole DC-removal high pass
#define BASS_BOOST_DB    4       // default low shelf below ~220 Hz (SETTINGS.TXT bass_boost)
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
#define STATUS_PATH          "/STATUS.TXT"  // battery estimate for the desktop app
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

// ---------------------------------------------------------------- battery estimate
// v4 has no battery sensor, so charge is counted from typical currents.
#ifdef BOARD_V5
// Measured while idle. The ADC is busy with the mic while recording, so charge
// is counted from the last measurement until the recording ends.
#define BATTERY_MAH          500
#define BATT_RECORD_MA       75.0f
#define BATT_IDLE_MA         40.0f
#define BATT_SLEEP_MA        0.1f     // mic unpowered, screen asleep
#define BATT_CHARGE_MA       200.0f
#define VBAT_READ_MS         5000
#else
#define BATTERY_MAH          1250     // default; SETTINGS.TXT battery_mah
#define BATT_RECORD_MA       75.0f    // recording: CPU 160 MHz, ADC, SD writes, mic
#define BATT_IDLE_MA         35.0f    // awake, idle
#define BATT_SLEEP_MA        3.5f     // deep sleep, mostly the always-on mic
#define BATT_CHARGE_MA       90.0f    // net charge while plugged into a computer
#endif
#define BATT_SAVE_MS         60000    // save the running figure to flash this often


// ---------------------------------------------------------------- v5: screen, Wi-Fi sync
#define SCREEN_ON_MS         10000    // dark this long after the last button press
#define SCREEN_REFRESH_MS    250
#define SCREEN_TOAST_MS      1500
#define SCREEN_CONTRAST      90       // 0..255

#define CPU_MHZ_WIFI         160
#define WIFI_JOIN_MS         12000    // give up when home Wi-Fi isn't found by then
#define WIFI_AUTO_WINDOW_MS  120000   // after a recording: stay up this long without a download
#define WIFI_MANUAL_WINDOW_MS 600000  // same, when turned on with PWR
#define WIFI_CHARGE_WINDOW_MS 600000  // same, when started by plugging in to charge
#define PLUG_CHECK_MS        250
#define PLUG_SETTLE_MS       3000     // time for a computer to show itself, which gets the USB drive
#define WIFI_HOSTNAME        "pocketrec"   // http://pocketrec.local/
#define WIFI_USER            "recorder"    // the password is sync_key in SETTINGS.TXT

#define SERIAL_BAUD          115200
