// SETTINGS.TXT parser. Plain C++ with no Arduino dependency, so it can be
// unit tested on a computer (see firmware/test_native).
//
// Format: one `name = value` per line. Blank lines and lines starting with #
// are ignored. Names are case-insensitive. Unknown names and bad values are
// reported and skipped, leaving the default in place.
#pragma once

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

struct Settings {
  int micGainDb = 60;          // 40, 50 or 60
  float digitalGain = 1.0f;    // 0.25 .. 16
  int idleSleepMinutes = 5;    // 0 = never, max 240
  bool usbDrive = true;
  int bassBoostDb = 4;         // low shelf, 0 .. 12 dB
  int batteryMah = 1250;       // LiPo capacity, 100 .. 10000
  // v5 only: home Wi-Fi sync. Off until a name is set.
  char wifiName[33] = "";
  char wifiPassword[64] = "";  // empty = open network
  char syncKey[33] = "";       // password a computer needs to fetch recordings
};

namespace settings_parse {

inline char* trim(char* s) {
  while (*s && isspace((unsigned char)*s)) s++;
  char* e = s + strlen(s);
  while (e > s && isspace((unsigned char)e[-1])) *--e = 0;
  return s;
}

inline bool parseBool(const char* v, bool& out) {
  if (!strcasecmp(v, "yes") || !strcasecmp(v, "on") || !strcasecmp(v, "true") || !strcmp(v, "1")) {
    out = true;
    return true;
  }
  if (!strcasecmp(v, "no") || !strcasecmp(v, "off") || !strcasecmp(v, "false") || !strcmp(v, "0")) {
    out = false;
    return true;
  }
  return false;
}

inline bool parseInt(const char* v, long lo, long hi, int& out) {
  char* end;
  long n = strtol(v, &end, 10);
  if (end == v || *trim(end) || n < lo || n > hi) return false;
  out = int(n);
  return true;
}

inline bool parseText(const char* v, size_t lo, size_t hi, char* out) {
  size_t n = strlen(v);
  if (n < lo || n > hi) return false;
  memcpy(out, v, n + 1);
  return true;
}

// Parses one line into `s`. Returns false and fills `err` when the line is
// not blank/comment and could not be applied.
inline bool parseLine(Settings& s, const char* line, char* err, size_t errLen) {
  char buf[160];
  snprintf(buf, sizeof buf, "%s", line);
  char* t = trim(buf);
  if (!*t || *t == '#') return true;

  char* eq = strchr(t, '=');
  if (!eq) {
    snprintf(err, errLen, "no '=' in \"%s\"", t);
    return false;
  }
  *eq = 0;
  char* key = trim(t);
  char* val = trim(eq + 1);

  if (!strcasecmp(key, "mic_gain")) {
    int g;
    if (parseInt(val, 40, 60, g) && (g == 40 || g == 50 || g == 60)) {
      s.micGainDb = g;
      return true;
    }
    snprintf(err, errLen, "mic_gain must be 40, 50 or 60");
    return false;
  }
  if (!strcasecmp(key, "digital_gain")) {
    char* end;
    float g = strtof(val, &end);
    if (end != val && !*trim(end) && g >= 0.25f && g <= 16.0f) {
      s.digitalGain = g;
      return true;
    }
    snprintf(err, errLen, "digital_gain must be 0.25 to 16");
    return false;
  }
  if (!strcasecmp(key, "idle_sleep_minutes")) {
    if (parseInt(val, 0, 240, s.idleSleepMinutes)) return true;
    snprintf(err, errLen, "idle_sleep_minutes must be 0 to 240");
    return false;
  }
  if (!strcasecmp(key, "usb_drive")) {
    if (parseBool(val, s.usbDrive)) return true;
    snprintf(err, errLen, "usb_drive must be yes or no");
    return false;
  }
  if (!strcasecmp(key, "bass_boost")) {
    if (parseInt(val, 0, 12, s.bassBoostDb)) return true;
    snprintf(err, errLen, "bass_boost must be 0 to 12");
    return false;
  }
  if (!strcasecmp(key, "battery_mah")) {
    if (parseInt(val, 100, 10000, s.batteryMah)) return true;
    snprintf(err, errLen, "battery_mah must be 100 to 10000");
    return false;
  }
  if (!strcasecmp(key, "home_wifi_name")) {
    if (parseText(val, 0, sizeof s.wifiName - 1, s.wifiName)) return true;
    snprintf(err, errLen, "home_wifi_name must be at most 32 characters");
    return false;
  }
  if (!strcasecmp(key, "home_wifi_password")) {
    if (!*val || strlen(val) >= 8)
      if (parseText(val, 0, sizeof s.wifiPassword - 1, s.wifiPassword)) return true;
    snprintf(err, errLen, "home_wifi_password must be 8 to 63 characters, or empty");
    return false;
  }
  if (!strcasecmp(key, "sync_key")) {
    if (parseText(val, 8, sizeof s.syncKey - 1, s.syncKey)) return true;
    snprintf(err, errLen, "sync_key must be 8 to 32 characters");
    return false;
  }
  // The old access-point sync was removed; older cards still have this line, so it is
  // accepted and ignored rather than logged as an error.
  if (!strcasecmp(key, "wifi_password")) return true;
  snprintf(err, errLen, "unknown setting \"%s\"", key);
  return false;
}

}  // namespace settings_parse

// Written to the card when SETTINGS.TXT is missing.
static const char SETTINGS_DEFAULT_TEXT[] =
    "# PocketRecorder settings. Edit on your computer, then eject the card.\n"
    "# Changes apply the next time the recorder wakes up.\n"
    "\n"
    "# Microphone maximum gain in dB: 60 for a room, 50 or 40 for loud close speech.\n"
    "mic_gain = 60\n"
    "\n"
    "# Extra gain applied in software, 0.25 to 16. 1.0 = none.\n"
    "digital_gain = 1.0\n"
    "\n"
    "# Bass boost in dB below ~220 Hz, 0 to 12. Makes the small mic sound less thin.\n"
    "bass_boost = 4\n"
    "\n"
    "# Minutes idle before deep sleep. 0 = never.\n"
    "idle_sleep_minutes = 5\n"
    "\n"
    "# Show the card as a USB drive when plugged into a computer: yes or no.\n"
    "usb_drive = yes\n"
    "\n"
    "# Battery size in mAh, for the battery estimate shown in the desktop app.\n"
#ifdef BOARD_V5
    "battery_mah = 500\n";

// Added to a v5 card that has no sync_key yet; %s is a random key.
static const char SETTINGS_WIFI_TEXT[] =
    "\n"
    "# Home Wi-Fi (2.4 GHz). The recorder joins it after each recording, or when you\n"
    "# tap PWR, so your computer can fetch recordings. Leave the name empty for no Wi-Fi.\n"
    "# The password is stored here as plain text.\n"
    "home_wifi_name =\n"
    "home_wifi_password =\n"
    "# Fetching recordings needs user name \"recorder\" and this password.\n"
    "sync_key = %s\n";
#else
    "battery_mah = 1250\n";
#endif
