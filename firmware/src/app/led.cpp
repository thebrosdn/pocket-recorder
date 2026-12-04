#include "led.h"

#include "config.h"

void StatusLed::begin(uint8_t pin) {
  pin_ = pin;
  pinMode(pin_, OUTPUT);
  lit_ = true;  // force the first write
  write(false);
}

void StatusLed::write(bool on) {
  if (on == lit_) return;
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
    case WIFI: {
      const uint32_t blink = LED_WIFI_ON_MS + LED_WIFI_GAP_MS;
      uint32_t t = now % LED_WIFI_PERIOD_MS;
      write(t < 2 * blink && t % blink < LED_WIFI_ON_MS);
      break;
    }
    case USB_DRIVE:
      write(now % LED_USB_PERIOD_MS < LED_USB_ON_MS);
      break;
  }
}
