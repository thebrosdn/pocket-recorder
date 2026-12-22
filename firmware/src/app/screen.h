// v5 screen: 0.96" 128x64 SSD1306 on I2C, mounted upside down on the board.
// It goes dark SCREEN_ON_MS after the last button press. A missing screen is
// not an error: the recorder still works, every call just does nothing.
#pragma once

#include <stdint.h>

namespace screen {

enum Mode : uint8_t { IDLE, RECORDING, USB_DRIVE, WIFI_JOINING, WIFI_READY, WIFI_SENDING, NO_CARD, CARD_FULL };

struct View {
  Mode mode = IDLE;
  int batteryPercent = -1;      // negative = unknown
  bool charging = false;        // shows CHG: the level can't be measured then
  uint32_t seconds = 0;         // recording length
  uint16_t marks = 0;
  int peak = 0;                 // 0..32767
  uint64_t freeBytes = 0;
  const char* detail = "";      // file being sent, or the Wi-Fi address
};

bool begin();                       // false when no screen answers
void wake(uint32_t now);            // light it, or keep it lit
bool lit();
bool present();
void toast(const char* text, uint32_t now);  // short message; also lights the screen
bool due(uint32_t now);             // lit and time to redraw
void draw(const View& v, uint32_t now);
void update(uint32_t now);          // turns it off when its time is up
void sleep();                       // off, before deep sleep

}  // namespace screen
