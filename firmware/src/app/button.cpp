#include "button.h"

#include "config.h"

void Button::begin(uint8_t pin, uint32_t longMs) {
  pin_ = pin;
  longMs_ = longMs;
  pinMode(pin_, INPUT_PULLUP);
  raw_ = down_ = digitalRead(pin_) == LOW;
  armed_ = !down_;
  rawChangedAt_ = millis();
}

void Button::update(uint32_t now) {
  bool raw = digitalRead(pin_) == LOW;
  if (raw != raw_) {
    raw_ = raw;
    rawChangedAt_ = now;
  }

  if (raw_ != down_ && now - rawChangedAt_ >= DEBOUNCE_MS) {
    down_ = raw_;
    if (!armed_) {
      if (!down_) armed_ = true;
      return;
    }
    if (down_) {
      downAt_ = now;
      longFired_ = false;
      evPress_ = true;
    } else if (!longFired_) {
      evShort_ = true;
    }
  }

  if (armed_ && down_ && !longFired_ && longMs_ && now - downAt_ >= longMs_) {
    longFired_ = true;
    evLong_ = true;
  }
}
