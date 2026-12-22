// Single status LED: a background mode plus short non-blocking flash overlays.
#pragma once

#include <Arduino.h>

class StatusLed {
 public:
  enum Mode : uint8_t { OFF, SOLID, IDLE, SD_ERROR, USB_DRIVE };

  void begin(int pin);  // negative: this board has no LED
  void setMode(Mode m) { mode_ = m; }
  // Temporarily overrides the mode with `count` blinks.
  void flash(uint8_t count, uint16_t onMs, uint16_t offMs);
  // Blocks for the whole blink. Used at boot and right before sleep.
  void blinkBlocking(uint16_t onMs);
  void update(uint32_t now);

 private:
  void write(bool on);

  int pin_ = -1;
  Mode mode_ = OFF;
  bool lit_ = false;

  uint8_t flashCount_ = 0;
  uint16_t flashOn_ = 0, flashOff_ = 0;
  uint32_t flashStart_ = 0;
  bool flashArmed_ = false;  // start time is taken on the next update()
};
