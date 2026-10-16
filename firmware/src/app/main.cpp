// Pocket recorder main firmware.
//   REC short press  -> start / stop recording to /REC####.WAV
//                       (in Wi-Fi sync mode: Wi-Fi off, then start recording)
//   PWR short press  -> Wi-Fi sync mode on / off (retries a missing card first)
//   PWR hold 1.5 s   -> deep sleep; PWR press wakes (fresh boot)
//   5 min idle       -> deep sleep (Wi-Fi mode: 10 min without requests -> off)
#include <Arduino.h>
#include <driver/rtc_io.h>
#include <esp_sleep.h>

#include "button.h"
#include "config.h"
#include "led.h"
#include "recorder.h"
#include "storage.h"
#include "wifi_sync.h"

namespace {

StatusLed led;
Button recBtn, pwrBtn;
bool g_sdOk = false;
bool g_recorderOk = false;
uint32_t g_lastActivity = 0;

void startRecording() {
  if (!g_recorderOk) return;
  if (!storage::mounted() && !storage::mount()) {
    g_sdOk = false;
    return;
  }
  File f;
  char name[16];
  if (!storage::openNextRecording(f, name, sizeof name)) {
    storage::unmount();
    g_sdOk = false;
    return;
  }
  g_sdOk = true;
  setCpuFrequencyMhz(CPU_MHZ_RECORDING);
  recorder::start(f);
  Serial.printf("[rec] recording %s\n", name);
}

void stopRecording() {
  recorder::Stats s = recorder::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  Serial.printf("[rec] stopped: %.1f s, %u dropped samples, measured %.1f Hz%s\n",
                s.dataBytes / 2.0f / SAMPLE_RATE_HZ, (unsigned)s.droppedSamples,
                s.measuredRateHz, s.writeError ? ", SD WRITE ERROR" : "");
  if (s.writeError) {
    storage::unmount();
    g_sdOk = false;
  }
}

void stopWifi() {
  wifisync::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
}

void toggleWifi() {
  if (recorder::recording()) return;
  if (wifisync::active()) return stopWifi();
  if (!g_sdOk) g_sdOk = storage::mount();
  if (!g_sdOk) return;  // error pattern keeps showing
  setCpuFrequencyMhz(CPU_MHZ_WIFI);
  if (!wifisync::start()) setCpuFrequencyMhz(CPU_MHZ_IDLE);
}

[[noreturn]] void goToSleep() {
  if (recorder::recording()) stopRecording();
  stopWifi();
  storage::unmount();
  Serial.println("[pwr] deep sleep");

  led.setMode(StatusLed::OFF);
  led.update(millis());
  led.blinkBlocking(LED_SLEEP_MS);

  // A held PWR button would wake the chip straight away.
  while (digitalRead(PIN_PWR) == LOW) delay(10);
  delay(DEBOUNCE_MS);

  rtc_gpio_pullup_en(GPIO_NUM_2);
  rtc_gpio_pulldown_dis(GPIO_NUM_2);
  esp_sleep_enable_ext0_wakeup(GPIO_NUM_2, 0);
  Serial.flush();
  esp_deep_sleep_start();
}

}  // namespace

void setup() {
  Serial.begin(SERIAL_BAUD);
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  // Wi-Fi and Bluetooth are never initialised, so the radios stay off.

  rtc_gpio_deinit(GPIO_NUM_2);  // back to a normal GPIO after an ext0 wake
  led.begin(PIN_LED);
  recBtn.begin(PIN_REC, 0);
  pwrBtn.begin(PIN_PWR, PWR_HOLD_SLEEP_MS);
  recorder::applyMicGain();
  wifisync::setBusyHook([] { led.update(millis()); });

  led.blinkBlocking(LED_BOOT_MS);
  Serial.printf("[boot] wake cause %d\n", (int)esp_sleep_get_wakeup_cause());

  g_recorderOk = recorder::begin();
  g_sdOk = g_recorderOk && storage::mount();
  g_lastActivity = millis();
}

void loop() {
  uint32_t now = millis();
  recBtn.update(now);
  pwrBtn.update(now);

  if (recBtn.pressed()) {
    g_lastActivity = now;
    if (recorder::recording()) {
      stopRecording();
    } else {
      if (wifisync::active()) stopWifi();
      startRecording();
    }
  }
  if (pwrBtn.longPress()) goToSleep();
  if (pwrBtn.shortPress()) {
    g_lastActivity = now;
    toggleWifi();
  }

  if (recorder::recording() && recorder::failed()) stopRecording();
  if (recorder::recording()) g_lastActivity = now;

  if (wifisync::active()) {
    wifisync::loop();
    now = millis();  // a download may have kept loop() busy for minutes
    if (now - wifisync::lastRequestMs() >= WIFI_IDLE_TIMEOUT_MS) stopWifi();
    g_lastActivity = now;  // the normal idle timer starts once Wi-Fi is off
  }
  if (now - g_lastActivity >= IDLE_TIMEOUT_MS) goToSleep();

  if (recorder::recording()) {
    led.setMode(StatusLed::SOLID);
  } else if (wifisync::active()) {
    led.setMode(StatusLed::WIFI);
  } else {
    led.setMode(g_sdOk ? StatusLed::IDLE : StatusLed::SD_ERROR);
  }
  led.update(now);
  delay(5);
}
