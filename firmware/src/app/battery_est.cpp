#include "battery_est.h"

#include <Arduino.h>
#include <Preferences.h>
#include <SD.h>
#include <sys/time.h>

#include "config.h"
#include "event_log.h"
#include "settings.h"

namespace battery_est {
namespace {

// Survive deep sleep (not power loss): when sleep began, by the RTC clock.
RTC_DATA_ATTR int64_t g_sleepStartUs = 0;

float g_mah = -1;         // charge left
State g_state = IDLE;
uint32_t g_lastMs = 0;
uint32_t g_lastSaveMs = 0;

int64_t rtcNowUs() {
  timeval tv;
  gettimeofday(&tv, nullptr);
  return int64_t(tv.tv_sec) * 1000000 + tv.tv_usec;
}

float capacity() { return float(settings::get().batteryMah); }

void clampCharge() {
  if (g_mah > capacity()) g_mah = capacity();
  if (g_mah < 0) g_mah = 0;
}

void save() {
  Preferences p;
  if (p.begin("battery", false)) {
    p.putFloat("mah", g_mah);
    p.end();
  }
  g_lastSaveMs = millis();
}

float drawMa(State s) {
  switch (s) {
    case RECORDING: return BATT_RECORD_MA;
    case CHARGING:  return -BATT_CHARGE_MA;
    default:        return BATT_IDLE_MA;
  }
}

}  // namespace

void begin() {
  Preferences p;
  bool known = false;
  if (p.begin("battery", true)) {
    known = p.isKey("mah");
    g_mah = p.getFloat("mah", 0);
    p.end();
  }
  if (!known) g_mah = capacity();  // first boot ever: assume a charged cell

  // Deep sleep just ended: the RTC clock kept running through it.
  if (esp_reset_reason() == ESP_RST_DEEPSLEEP && g_sleepStartUs > 0) {
    int64_t slept = rtcNowUs() - g_sleepStartUs;
    if (slept > 0) g_mah -= BATT_SLEEP_MA * float(slept) / 3.6e9f;
  }
  g_sleepStartUs = 0;
  clampCharge();
  g_lastMs = g_lastSaveMs = millis();
}

void update(State s) {
  uint32_t now = millis();
  uint32_t dt = now - g_lastMs;
  if (dt < 1000 && s == g_state) return;
  g_mah -= drawMa(g_state) * float(dt) / 3.6e6f;
  clampCharge();
  g_lastMs = now;
  g_state = s;
  if (now - g_lastSaveMs >= BATT_SAVE_MS) save();
}

void beforeSleep() {
  update(IDLE);
  save();
  g_sleepStartUs = rtcNowUs();
}

void setMeasured(int percent) {
  g_mah = capacity() * float(percent) / 100.0f;
  clampCharge();
}

void markFull() {
  g_mah = capacity();
  save();
}

float mahLeft() { return g_mah; }

int percent() { return int(g_mah * 100.0f / capacity() + 0.5f); }

uint32_t recordMinutesLeft() { return uint32_t(g_mah / BATT_RECORD_MA * 60.0f); }

bool writeStatusFile() {
  update(g_state);
  save();
  File f = SD.open(STATUS_PATH, FILE_WRITE);
  if (!f) return false;
  f.printf(
      "# Written by the recorder each time it is plugged into a computer.\n"
#ifdef BOARD_V5
      "# Battery figures come from the battery voltage.\n"
#else
      "# Battery figures are estimates: the recorder can't measure its battery.\n"
#endif
      "battery_percent = %d\n"
      "battery_mah_left = %d\n"
      "battery_mah = %d\n"
      "record_minutes_left = %lu\n"
      "boot = %lu\n"
      "firmware = " __DATE__ "\n",
      percent(), int(g_mah + 0.5f), settings::get().batteryMah,
      (unsigned long)recordMinutesLeft(), (unsigned long)evlog::bootNumber());
  f.close();
  return true;
}

}  // namespace battery_est
