#include "led.h"

#include "config.h"

void StatusLed::begin(int pin) {
  pin_ = pin;
  if (pin_ < 0) return;
  pinMode(pin_, OUTPUT);
  lit_ = true;  // force the first write
  write(false);
}

void StatusLed::write(bool on) {
  if (pin_ < 0 || on == lit_) return;
  lit_ = on;
  digitalWrite(pin_, on ? HIGH : LOW);
}

void StatusLed::flash(uint8_t count, uint16_t onMs, uint16_t offMs) {
  flashCount_ = count;
  flashOn_ = onMs;
  flashOff_ = offMs;
  flashArmed_ = true;
}

void StatusLed::blinkBlocking(uint16_t onMs) {
  if (pin_ < 0) return;
  write(true);
  delay(onMs);
  write(false);
  delay(onMs / 2);
}

void StatusLed::update(uint32_t now) {
  if (flashArmed_) {
    flashArmed_ = false;
    flashStart_ = now;
  }
  if (flashCount_) {
    uint32_t period = flashOn_ + flashOff_;
    uint32_t t = now - flashStart_;
    if (t / period < flashCount_) {
      write(t % period < flashOn_);
      return;
    }
    flashCount_ = 0;
  }

  switch (mode_) {
    case OFF:
      write(false);
      break;
    case SOLID:
      write(true);
      break;
    case IDLE:
      write(now % LED_IDLE_PERIOD_MS < LED_IDLE_ON_MS);
      break;
    case SD_ERROR: {
      const uint32_t blink = LED_ERR_ON_MS + LED_ERR_OFF_MS;
      const uint32_t burst = 3 * blink;
      uint32_t t = now % (burst + LED_ERR_GAP_MS);
      write(t < burst && t % blink < LED_ERR_ON_MS);
      break;
    }
    case USB_DRIVE:
      write(now % LED_USB_PERIOD_MS < LED_USB_ON_MS);
      break;
  }
}
