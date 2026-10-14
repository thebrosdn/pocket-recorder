// Debounced active-low push button with press / short-release / long-hold events.
// Each event getter returns true once and clears the event.
#pragma once

#include <Arduino.h>

class Button {
 public:
  void begin(uint8_t pin, uint32_t longMs);
  void update(uint32_t now);

  bool pressed() { return take(evPress_); }      // debounced press edge
  bool shortPress() { return take(evShort_); }   // released before longMs
  bool longPress() { return take(evLong_); }     // held for longMs (fires while held)
  bool isDown() const { return down_; }

 private:
  static bool take(bool& ev) {
    bool v = ev;
    ev = false;
    return v;
  }

  uint8_t pin_ = 0;
  uint32_t longMs_ = 0;
  bool raw_ = false, down_ = false;
  uint32_t rawChangedAt_ = 0, downAt_ = 0;
  bool longFired_ = false;
  // A button already held at boot (e.g. the press that woke the chip) is
  // ignored until it has been released once.
  bool armed_ = false;
  bool evPress_ = false, evShort_ = false, evLong_ = false;
};
