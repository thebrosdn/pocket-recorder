#include "settings.h"

#include <Arduino.h>
#include <SD.h>

#include "config.h"
#include "storage.h"
#include "event_log.h"

namespace settings {
namespace {

Settings makeDefaults() {
  Settings s;
  s.micGainDb = MIC_GAIN_MODE == MIC_GAIN_40DB ? 40 : MIC_GAIN_MODE == MIC_GAIN_50DB ? 50 : 60;
  s.digitalGain = DIGITAL_GAIN;
  s.idleSleepMinutes = IDLE_TIMEOUT_MIN;
  s.batteryMah = BATTERY_MAH;
  s.bassBoostDb = BASS_BOOST_DB;
  return s;
}

Settings g_settings = makeDefaults();

}  // namespace

const Settings& get() { return g_settings; }

void load() {
  g_settings = makeDefaults();
  if (!storage::mounted()) return;

  if (!SD.exists(SETTINGS_PATH)) {
    File f = SD.open(SETTINGS_PATH, FILE_WRITE);
    if (f) {
      f.print(SETTINGS_DEFAULT_TEXT);
      f.close();
      evlog::log("settings: wrote default " SETTINGS_PATH);
    }
    return;
  }

  File f = SD.open(SETTINGS_PATH, FILE_READ);
  if (!f) return;
  int lineNo = 0;
  while (f.available()) {
    String line = f.readStringUntil('\n');
    lineNo++;
    char err[96];
    if (!settings_parse::parseLine(g_settings, line.c_str(), err, sizeof err))
      evlog::log("settings: line %d ignored: %s", lineNo, err);
  }
  f.close();
  evlog::log("settings: mic %d dB, gain %.2f, bass +%d dB, sleep %d min, usb drive %s, battery %d mAh",
              g_settings.micGainDb, g_settings.digitalGain, g_settings.bassBoostDb, g_settings.idleSleepMinutes,
              g_settings.usbDrive ? "on" : "off", g_settings.batteryMah);
}

}  // namespace settings
