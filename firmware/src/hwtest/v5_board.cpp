// First power-up check for a freshly soldered v5 board. Run it on USB, first
// without the battery. Results show on the screen and on serial once a second:
//   screen  found at 0x3C        buttons  held = 1
//   mic     swing in mV: speak and it should jump (power is on pin D6)
//   battery volts at the cell, or "USB power" while plugged in: unplug with the
//           battery fitted to read it                          card     size in MB
#include <Arduino.h>
#include <SD.h>
#include <SPI.h>
#include <U8g2lib.h>
#include <Wire.h>

#include "config.h"

U8G2_SSD1306_128X64_NONAME_F_HW_I2C u8g2(U8G2_R2, U8X8_PIN_NONE, OLED_SCL, OLED_SDA);
SPIClass sdSpi(FSPI);
bool screenOk = false;
uint64_t cardMb = 0;

void setup() {
  Serial.begin(SERIAL_BAUD);
  delay(2000);
  pinMode(PIN_REC, INPUT_PULLUP);
  pinMode(PIN_PWR, INPUT_PULLUP);
  pinMode(MIC_GAIN, INPUT);  // 60 dB
  analogSetPinAttenuation(PIN_VBAT, ADC_2_5db);
  pinMode(PIN_MIC_POWER, OUTPUT);
  digitalWrite(PIN_MIC_POWER, HIGH);

  Wire.begin(OLED_SDA, OLED_SCL);
  Wire.beginTransmission(0x3C);
  screenOk = Wire.endTransmission() == 0;
  if (screenOk) u8g2.begin();

  sdSpi.begin(SD_SCK, SD_MISO, SD_MOSI, SD_CS);
  if (SD.begin(SD_CS, sdSpi, SD_SPI_HZ)) cardMb = SD.cardSize() / (1024 * 1024);
}

void loop() {
  uint32_t lo = 9999, hi = 0, t0 = millis();
  while (millis() - t0 < 300) {
    uint32_t mv = analogReadMilliVolts(MIC_OUT);
    if (mv < lo) lo = mv;
    if (mv > hi) hi = mv;
  }
  uint32_t pin = analogReadMilliVolts(PIN_VBAT);
  bool usb = pin > VBUS_PRESENT_MV;  // the battery can't be read while plugged in

  char l[4][32];
  snprintf(l[0], sizeof l[0], "REC %d  PWR %d", digitalRead(PIN_REC) == LOW, digitalRead(PIN_PWR) == LOW);
  snprintf(l[1], sizeof l[1], "Mic %lu-%lu mV", (unsigned long)lo, (unsigned long)hi);
  if (usb) snprintf(l[2], sizeof l[2], "USB power: yes");
  else snprintf(l[2], sizeof l[2], "Battery %.2f V", pin * VBAT_DIVIDER / 1000.0f);
  snprintf(l[3], sizeof l[3], cardMb ? "Card %lu MB" : "Card NOT FOUND", (unsigned long)cardMb);
  Serial.printf("screen %s | %s | %s | %s | %s\n", screenOk ? "ok" : "NOT FOUND", l[0], l[1], l[2], l[3]);
  if (screenOk) {
    u8g2.clearBuffer();
    u8g2.setFont(u8g2_font_6x12_tr);
    for (int i = 0; i < 4; i++) u8g2.drawStr(0, 12 + 16 * i, l[i]);
    u8g2.sendBuffer();
  }
}
