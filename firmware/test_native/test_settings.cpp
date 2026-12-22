// Host-side tests for the plain-C++ parts of the firmware.
//   g++ -std=c++17 -Wall -Werror -I../src/app test_settings.cpp -o t && ./t
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

#include "settings_parse.h"

#ifdef BOARD_V5
constexpr int DEFAULT_MAH = 500;
#else
constexpr int DEFAULT_MAH = 1250;
#endif

static int failures = 0;
#define CHECK(c)                                              \
  do {                                                        \
    if (!(c)) {                                               \
      printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c);     \
      failures++;                                             \
    }                                                         \
  } while (0)

static bool line(Settings& s, const char* l) {
  char err[96] = "";
  return settings_parse::parseLine(s, l, err, sizeof err);
}

int main() {
  Settings s;
  // defaults
  CHECK(s.micGainDb == 60 && s.usbDrive && s.idleSleepMinutes == 5);

  // blank lines, comments, whitespace, CRLF
  CHECK(line(s, ""));
  CHECK(line(s, "   "));
  CHECK(line(s, "# mic_gain = 40"));
  CHECK(s.micGainDb == 60);
  CHECK(line(s, "  MIC_GAIN =  50 \r"));
  CHECK(s.micGainDb == 50);

  // mic gain only accepts the three hardware values
  CHECK(!line(s, "mic_gain = 45"));
  CHECK(!line(s, "mic_gain = loud"));
  CHECK(s.micGainDb == 50);
  CHECK(line(s, "mic_gain=40"));
  CHECK(s.micGainDb == 40);

  // digital gain range
  CHECK(line(s, "digital_gain = 2.5"));
  CHECK(fabsf(s.digitalGain - 2.5f) < 1e-6f);
  CHECK(!line(s, "digital_gain = 0"));
  CHECK(!line(s, "digital_gain = 2.5x"));
  CHECK(fabsf(s.digitalGain - 2.5f) < 1e-6f);

  // idle sleep
  CHECK(line(s, "idle_sleep_minutes = 0"));
  CHECK(s.idleSleepMinutes == 0);
  CHECK(!line(s, "idle_sleep_minutes = -1"));
  CHECK(!line(s, "idle_sleep_minutes = 999"));
  CHECK(s.idleSleepMinutes == 0);

  // booleans
  CHECK(line(s, "usb_drive = no"));
  CHECK(!s.usbDrive);
  CHECK(line(s, "usb_drive = YES"));
  CHECK(s.usbDrive);
  CHECK(!line(s, "usb_drive = maybe"));

  // bass boost
  CHECK(line(s, "bass_boost = 6") && s.bassBoostDb == 6);
  CHECK(!line(s, "bass_boost = 20"));

  // battery size
  CHECK(line(s, "battery_mah = 1250"));
  CHECK(s.batteryMah == 1250);
  CHECK(!line(s, "battery_mah = 50"));
  CHECK(s.batteryMah == 1250);

  // wifi_password from older cards is accepted and ignored
  CHECK(line(s, "wifi_password = pocketrec"));
  CHECK(line(s, "wifi_password = x"));

  // home Wi-Fi
  CHECK(!s.wifiName[0] && !s.wifiPassword[0] && !s.syncKey[0]);
  CHECK(line(s, "home_wifi_name = My Home = 5\r") && !strcmp(s.wifiName, "My Home = 5"));
  CHECK(!line(s, "home_wifi_name = 123456789012345678901234567890123"));
  CHECK(line(s, "home_wifi_password = p#ss word") && !strcmp(s.wifiPassword, "p#ss word"));
  CHECK(!line(s, "home_wifi_password = short") && !strcmp(s.wifiPassword, "p#ss word"));
  CHECK(line(s, "home_wifi_password =") && !s.wifiPassword[0]);
  CHECK(!line(s, "sync_key = short") && !s.syncKey[0]);
  CHECK(!line(s, "sync_key ="));
  CHECK(line(s, "sync_key = abcdefgh2345") && !strcmp(s.syncKey, "abcdefgh2345"));
  CHECK(line(s, "home_wifi_name =") && !s.wifiName[0]);

  // junk
  CHECK(!line(s, "nonsense"));
  CHECK(!line(s, "colour = orange"));

  // the default file parses cleanly and gives the defaults
  Settings d;
  d.micGainDb = 0;
  d.usbDrive = false;
  char buf[sizeof SETTINGS_DEFAULT_TEXT];
  memcpy(buf, SETTINGS_DEFAULT_TEXT, sizeof buf);
  for (char* l = strtok(buf, "\n"); l; l = strtok(nullptr, "\n")) CHECK(line(d, l));
  CHECK(d.micGainDb == 60 && d.usbDrive && d.idleSleepMinutes == 5 &&
        fabsf(d.digitalGain - 1.0f) < 1e-6f && d.batteryMah == DEFAULT_MAH && d.bassBoostDb == 4);

#ifdef BOARD_V5
  // the Wi-Fi block added to a new card parses cleanly: key set, Wi-Fi off
  char block[sizeof SETTINGS_WIFI_TEXT + 16];
  snprintf(block, sizeof block, SETTINGS_WIFI_TEXT, "abcdefgh2345");
  Settings n;
  for (char* l = strtok(block, "\n"); l; l = strtok(nullptr, "\n")) CHECK(line(n, l));
  CHECK(!n.wifiName[0] && !strcmp(n.syncKey, "abcdefgh2345"));
#endif

  printf(failures ? "%d FAILED\n" : "all settings tests passed\n", failures);
  return failures ? 1 : 0;
}
