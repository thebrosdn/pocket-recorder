// PocketRecorder firmware: the "OS" that runs the recorder.
//
//   REC tap          idle: start recording / recording: stop and save
//   PWR tap          idle: Wi-Fi sync on / off (retries a missing card first)
//                    recording: drop a bookmark (REC####.MRK)
//   PWR hold 1.5 s   save anything in progress, then deep sleep
//   REC or PWR       while asleep: wake to idle (long blink)
//   idle timeout     deep sleep (SETTINGS.TXT idle_sleep_minutes)
//   computer         idle + plugged into a computer: the card becomes a USB
//                    drive until it is ejected or unplugged (TinyUSB build)
//
// Everything runs from loop() except audio: the sampler and writer tasks in
// recorder.cpp move samples to the card without ever waiting on loop().
#include <Arduino.h>
#include <driver/rtc_io.h>
#include <esp_sleep.h>

#include "button.h"
#include "config.h"
#include "led.h"
#include "recorder.h"
#include "settings.h"
#include "storage.h"
#include "event_log.h"
#include "usb_disk.h"
#include "wifi_sync.h"

namespace {

StatusLed led;
Button recBtn, pwrBtn;
bool g_sdOk = false;
bool g_cardFull = false;
bool g_recorderOk = false;
uint32_t g_lastActivity = 0;
char g_recPath[20];

constexpr uint64_t WAKE_PINS_MASK = (1ULL << PIN_REC) | (1ULL << PIN_PWR);

void refuse() { led.flash(2, LED_REFUSE_ON_MS, LED_REFUSE_OFF_MS); }

// (Re)mounts the card and reloads everything that lives on it.
bool mountCard() {
  g_sdOk = storage::mount();
  g_cardFull = false;
  if (g_sdOk) {
    settings::load();
    recorder::applyMicGain();
  }
  return g_sdOk;
}

uint32_t idleTimeoutMs() {
  return uint32_t(settings::get().idleSleepMinutes) * 60UL * 1000UL;  // 0 = never
}

void startRecording() {
  if (!g_recorderOk) return refuse();
  if (!storage::mounted() && !mountCard()) return refuse();

  uint64_t free = storage::freeBytes();
  if (free <= CARD_RESERVE_BYTES + storage::WAV_HEADER_BYTES) {
    g_cardFull = true;
    evlog::log("rec refused: card full (%llu KB free)", free / 1024);
    return refuse();
  }
  uint64_t room = free - CARD_RESERVE_BYTES - storage::WAV_HEADER_BYTES;
  uint32_t maxData = room < MAX_RECORDING_BYTES ? uint32_t(room) : MAX_RECORDING_BYTES;

  File f;
  if (!storage::openNextRecording(f, g_recPath, sizeof g_recPath)) {
    storage::unmount();
    g_sdOk = false;
    evlog::log("rec refused: cannot create file");
    return;
  }
  g_sdOk = true;
  setCpuFrequencyMhz(CPU_MHZ_RECORDING);
  recorder::start(f, g_recPath, maxData);
  evlog::log("rec start %s (room for %lu min)", g_recPath + 1,
              (unsigned long)(maxData / 2 / SAMPLE_RATE_HZ / 60));
}

void stopRecording() {
  recorder::Stats s = recorder::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  evlog::log("rec stop %s: %.1f s, %u marks, %u dropped, %.1f Hz%s%s", g_recPath + 1,
              s.dataBytes / 2.0f / SAMPLE_RATE_HZ, s.marks, (unsigned)s.droppedSamples,
              s.measuredRateHz, s.cardFull ? ", CARD FULL" : "",
              s.writeError ? ", WRITE ERROR" : "");
  if (s.cardFull) g_cardFull = true;
  if (s.writeError) {
    storage::unmount();
    g_sdOk = false;
  }
}

void stopWifi() {
  if (!wifisync::active()) return;
  wifisync::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  evlog::log("wifi off");
}

void toggleWifi() {
  if (wifisync::active()) return stopWifi();
  if (!g_sdOk && !mountCard()) return;  // error pattern keeps showing
  setCpuFrequencyMhz(CPU_MHZ_WIFI);
  if (wifisync::start()) {
    evlog::log("wifi on");
  } else {
    setCpuFrequencyMhz(CPU_MHZ_IDLE);
    refuse();
  }
}

// A failed start is retried at most every USB_RETRY_MS and logged once per
// plug-in, so it can't hammer the card (it once wrote ~50 log lines a second).
uint32_t g_usbRetryAt = 0;
bool g_usbFailLogged = false;

void startUsbDrive(uint32_t now) {
  if (int32_t(now - g_usbRetryAt) < 0) return;
  if (!g_usbFailLogged) evlog::log("usb drive on");  // last line before the computer owns the card
  evlog::setCardWritable(false);
  if (!usbdisk::start()) {
    evlog::setCardWritable(true);
    if (!g_usbFailLogged) evlog::log("usb drive failed to start, retrying every %u s",
                                     unsigned(USB_RETRY_MS / 1000));
    g_usbFailLogged = true;
    g_usbRetryAt = now + USB_RETRY_MS;
    return;
  }
  g_usbFailLogged = false;
  setCpuFrequencyMhz(CPU_MHZ_USB);
}

void stopUsbDrive() {
  if (!usbdisk::active()) return;
  usbdisk::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  evlog::setCardWritable(true);
  // The computer may have added, deleted or edited files: remount to see them.
  mountCard();
  evlog::log("usb drive off%s", g_sdOk ? "" : ", card missing");
}

[[noreturn]] void goToSleep(const char* why) {
  if (recorder::recording()) stopRecording();
  stopWifi();
  stopUsbDrive();
  evlog::log("sleep (%s)", why);
  storage::unmount();

  led.setMode(StatusLed::OFF);
  led.update(millis());
  led.blinkBlocking(LED_SLEEP_MS);

  // A held button would wake the chip straight away.
  while (digitalRead(PIN_PWR) == LOW || digitalRead(PIN_REC) == LOW) delay(10);
  delay(DEBOUNCE_MS);

  // Either button wakes. The pull-ups live in the RTC domain, so keep it powered.
  esp_sleep_pd_config(ESP_PD_DOMAIN_RTC_PERIPH, ESP_PD_OPTION_ON);
  for (gpio_num_t pin : {(gpio_num_t)PIN_REC, (gpio_num_t)PIN_PWR}) {
    rtc_gpio_init(pin);
    rtc_gpio_set_direction(pin, RTC_GPIO_MODE_INPUT_ONLY);
    rtc_gpio_pullup_en(pin);
    rtc_gpio_pulldown_dis(pin);
  }
  esp_sleep_enable_ext1_wakeup(WAKE_PINS_MASK, ESP_EXT1_WAKEUP_ANY_LOW);
  Serial.flush();
  esp_deep_sleep_start();
}

const char* wakeReason() {
  uint32_t causes = esp_sleep_get_wakeup_causes();
  if (causes & BIT(ESP_SLEEP_WAKEUP_EXT1)) {
    uint64_t pins = esp_sleep_get_ext1_wakeup_status();
    return pins & (1ULL << PIN_REC) ? "REC" : "PWR";
  }
  if (causes & BIT(ESP_SLEEP_WAKEUP_EXT0)) return "PWR";
  return causes ? "other" : "power on or reset";
}

void updateLed(uint32_t now) {
  if (recorder::recording()) {
    led.setMode(StatusLed::SOLID);
  } else if (usbdisk::active()) {
    led.setMode(StatusLed::USB_DRIVE);
  } else if (wifisync::active()) {
    led.setMode(StatusLed::WIFI);
  } else {
    led.setMode(g_sdOk && !g_cardFull ? StatusLed::IDLE : StatusLed::SD_ERROR);
  }
  led.update(now);
}

}  // namespace

void setup() {
  Serial.begin(SERIAL_BAUD);
  Serial.setTxTimeoutMs(0);  // never stall when no terminal is listening
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  // Wi-Fi and Bluetooth stay off until Wi-Fi sync is turned on.

  // Back to normal GPIOs after a deep sleep wake.
  rtc_gpio_deinit((gpio_num_t)PIN_REC);
  rtc_gpio_deinit((gpio_num_t)PIN_PWR);
  led.begin(PIN_LED);
  recBtn.begin(PIN_REC, 0);
  pwrBtn.begin(PIN_PWR, PWR_HOLD_SLEEP_MS);
  usbdisk::begin();
  wifisync::setBusyHook([] { led.update(millis()); });

  led.blinkBlocking(LED_BOOT_MS);
  evlog::begin();

  g_recorderOk = recorder::begin();
  mountCard();  // also loads SETTINGS.TXT and sets the mic gain
  evlog::log("boot, woke by %s, card %s, firmware " __DATE__, wakeReason(),
              g_sdOk ? "ok" : "MISSING");
  if (!g_recorderOk) evlog::log("audio init FAILED (PSRAM or ADC)");
  g_lastActivity = millis();
}

void loop() {
  uint32_t now = millis();
  recBtn.update(now);
  pwrBtn.update(now);

  // ---- buttons
  if (pwrBtn.longPress()) goToSleep("PWR held");

  if (recBtn.pressed()) {
    g_lastActivity = now;
    if (recorder::recording()) {
      stopRecording();
    } else if (usbdisk::active()) {
      refuse();  // the computer owns the card; eject it first
    } else if (g_cardFull) {
      refuse();
    } else {
      stopWifi();
      startRecording();
    }
  }

  if (pwrBtn.shortPress()) {
    g_lastActivity = now;
    if (recorder::recording()) {
      float t = recorder::mark();
      if (t >= 0) {
        led.flash(1, 0, LED_MARK_OFF_MS);
        Serial.printf("[rec] bookmark at %.1f s\n", t);
      } else {
        refuse();
      }
    } else if (usbdisk::active()) {
      refuse();
    } else {
      toggleWifi();
    }
  }

  // ---- recording
  if (recorder::recording() && recorder::failed()) stopRecording();
  if (recorder::recording()) g_lastActivity = now;

  // ---- USB drive
  bool host = usbdisk::hostConnected();  // call every pass: it also clears the eject latch
  if (!host) {
    g_usbFailLogged = false;  // next plug-in starts fresh
    g_usbRetryAt = now;
  }
  if (usbdisk::active()) {
    if (!host || usbdisk::ejected()) stopUsbDrive();
    g_lastActivity = now;
  } else if (host && !usbdisk::ejected() && usbdisk::supported() && settings::get().usbDrive &&
             g_sdOk && !recorder::recording() && !wifisync::active()) {
    startUsbDrive(now);
  }

  // ---- Wi-Fi sync
  if (wifisync::active()) {
    wifisync::loop();
    now = millis();  // a download may have kept loop() busy for minutes
    if (now - wifisync::lastRequestMs() >= WIFI_IDLE_TIMEOUT_MS) stopWifi();
    g_lastActivity = now;  // the normal idle timer starts once Wi-Fi is off
  }

  // ---- idle sleep
  uint32_t timeout = idleTimeoutMs();
  if (timeout && now - g_lastActivity >= timeout) goToSleep("idle");

  updateLed(now);
  delay(5);
}
