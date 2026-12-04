// Host-side tests for the plain-C++ parts of the firmware.
//   g++ -std=c++17 -Wall -Werror -I../src/app test_settings.cpp -o t && ./t
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

#include "settings_parse.h"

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

  // wifi password length rules, spaces inside kept
  CHECK(!line(s, "wifi_password = short"));
  CHECK(line(s, "wifi_password = my secret pw"));
  CHECK(!strcmp(s.wifiPassword, "my secret pw"));
  CHECK(!line(s, "wifi_password = 0123456789012345678901234567890123456789012345678901234567890123"));
  CHECK(!strcmp(s.wifiPassword, "my secret pw"));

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
        fabsf(d.digitalGain - 1.0f) < 1e-6f && !strcmp(d.wifiPassword, "pocketrec"));

  printf(failures ? "%d FAILED\n" : "all settings tests passed\n", failures);
  return failures ? 1 : 0;
}
