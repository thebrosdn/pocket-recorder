#ifdef BOARD_V5
#include "screen.h"

#include <Arduino.h>
#include <U8g2lib.h>
#include <Wire.h>

#include "config.h"
#include "ui_format.h"

namespace screen {
namespace {

// R2: rotated 180 degrees, because the header is at the bottom of the screen.
U8G2_SSD1306_128X64_NONAME_F_HW_I2C u8g2(U8G2_R2, U8X8_PIN_NONE, OLED_SCL, OLED_SDA);
bool g_present = false, g_lit = false;
uint32_t g_litAt = 0, g_drawnAt = 0, g_toastAt = 0;
char g_toast[22] = "";

void centred(int y, const char* s) { u8g2.drawStr((128 - u8g2.getStrWidth(s)) / 2, y, s); }

void topBar(const View& v, const char* title) {
  u8g2.setFont(u8g2_font_6x12_tr);
  u8g2.drawStr(0, 10, title);
  if (v.batteryPercent < 0 && !v.charging) return;
  char b[12];
  if (v.charging) strlcpy(b, "CHG", sizeof b);
  else snprintf(b, sizeof b, "%d%%", v.batteryPercent);
  u8g2.drawStr(110 - u8g2.getStrWidth(b), 10, b);
  u8g2.drawFrame(113, 2, 13, 8);
  u8g2.drawBox(126, 4, 2, 4);
  if (!v.charging) u8g2.drawBox(115, 4, 9 * v.batteryPercent / 100, 4);
}

void bigAndSmall(const char* big, const char* small) {
  u8g2.setFont(u8g2_font_helvB14_tr);
  centred(38, big);
  u8g2.setFont(u8g2_font_6x12_tr);
  centred(58, small);
}

}  // namespace

bool begin() {
  Wire.begin(OLED_SDA, OLED_SCL);
  Wire.beginTransmission(0x3C);
  g_present = Wire.endTransmission() == 0;
  if (!g_present) return false;
  u8g2.setI2CAddress(0x3C * 2);
  u8g2.setBusClock(400000);
  u8g2.begin();
  u8g2.setContrast(SCREEN_CONTRAST);
  g_lit = true;
  g_litAt = millis();
  return true;
}

void wake(uint32_t now) {
  g_litAt = now;
  if (!g_present || g_lit) return;
  g_lit = true;
  g_drawnAt = now - SCREEN_REFRESH_MS;  // redraw straight away
  u8g2.clearBuffer();
  u8g2.sendBuffer();                    // never flash the old picture
  u8g2.setPowerSave(0);
}

bool lit() { return g_lit; }
bool present() { return g_present; }

void toast(const char* text, uint32_t now) {
  strlcpy(g_toast, text, sizeof g_toast);
  g_toastAt = now;
  wake(now);
  g_drawnAt = now - SCREEN_REFRESH_MS;
}

bool due(uint32_t now) { return g_lit && now - g_drawnAt >= SCREEN_REFRESH_MS; }

void draw(const View& v, uint32_t now) {
  if (!g_lit) return;
  g_drawnAt = now;
  if (g_toast[0] && now - g_toastAt >= SCREEN_TOAST_MS) g_toast[0] = 0;

  char s[32];
  u8g2.clearBuffer();
  switch (v.mode) {
    case RECORDING:
      topBar(v, "REC");
      if (now / 500 % 2) u8g2.drawDisc(24, 6, 3);
      u8g2.setFont(u8g2_font_logisoso18_tn);
      ui::clock(s, sizeof s, v.seconds);
      centred(37, s);
      u8g2.drawFrame(0, 42, 128, 7);
      u8g2.drawBox(2, 44, ui::meter(v.peak, 124), 3);
      u8g2.setFont(u8g2_font_6x12_tr);
      ui::roomLeft(s, sizeof s, v.freeBytes, SAMPLE_RATE_HZ * 2);
      u8g2.drawStr(0, 62, s);
      if (v.marks) {
        snprintf(s, sizeof s, "%u mark%s", v.marks, v.marks == 1 ? "" : "s");
        u8g2.drawStr(128 - u8g2.getStrWidth(s), 62, s);
      }
      break;
    case USB_DRIVE:
      topBar(v, "USB");
      bigAndSmall("USB drive", "Eject before unplug");
      break;
    case WIFI_JOINING:
      topBar(v, "WI-FI");
      bigAndSmall("Joining", "PWR = cancel");
      break;
    case WIFI_READY:
      topBar(v, "WI-FI");
      bigAndSmall("Ready to sync", v.detail);
      break;
    case WIFI_SENDING:
      topBar(v, "WI-FI");
      bigAndSmall("Sending", v.detail);
      break;
    case NO_CARD:
      topBar(v, "ERROR");
      bigAndSmall("No card", "PWR = try again");
      break;
    case CARD_FULL:
      topBar(v, "ERROR");
      bigAndSmall("Card full", "Clear it over USB");
      break;
    case IDLE:
      topBar(v, "READY");
      ui::roomLeft(s, sizeof s, v.freeBytes, SAMPLE_RATE_HZ * 2);
      bigAndSmall("Press REC", s);
      break;
  }
  if (g_toast[0]) {
    u8g2.setDrawColor(0);
    u8g2.drawBox(4, 16, 120, 32);
    u8g2.setDrawColor(1);
    u8g2.drawFrame(4, 16, 120, 32);
    u8g2.setFont(u8g2_font_6x12_tr);
    centred(36, g_toast);
  }
  u8g2.sendBuffer();  // about 25 ms; audio runs in its own tasks meanwhile
}

void update(uint32_t now) {
  if (g_lit && now - g_litAt >= SCREEN_ON_MS) sleep();
}

void sleep() {
  if (!g_present || !g_lit) return;
  u8g2.setPowerSave(1);
  g_lit = false;
}

}  // namespace screen
#endif  // BOARD_V5
