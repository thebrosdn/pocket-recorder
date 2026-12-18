// Step 1: LED and button check.
// Prints "alive" once a second, so a silent monitor means the sketch isn't
// running. The XIAO's own orange user LED (GPIO21) and the case LED (D7) both
// blink once a second; while REC or PWR is held the case LED stays on.
// Button changes and the raw pin levels are printed on the serial monitor.
#include <Arduino.h>

#include "config.h"

constexpr uint8_t ONBOARD_LED = 21;  // XIAO ESP32S3 user LED, lit when LOW

void setup() {
  Serial.begin(SERIAL_BAUD);
  pinMode(PIN_LED, OUTPUT);
  pinMode(ONBOARD_LED, OUTPUT);
  pinMode(PIN_REC, INPUT_PULLUP);
  pinMode(PIN_PWR, INPUT_PULLUP);
}

void loop() {
  static bool lastRec = false, lastPwr = false;
  static uint32_t lastAlive = 0;
  bool rec = digitalRead(PIN_REC) == LOW;
  bool pwr = digitalRead(PIN_PWR) == LOW;
  if (rec != lastRec) Serial.printf("REC %s\n", rec ? "pressed" : "released");
  if (pwr != lastPwr) Serial.printf("PWR %s\n", pwr ? "pressed" : "released");
  lastRec = rec;
  lastPwr = pwr;

  uint32_t now = millis();
  if (now - lastAlive >= 1000) {
    lastAlive = now;
    Serial.printf("alive %lus  REC pin=%d  PWR pin=%d  (1 = not pressed)\n",
                  (unsigned long)(now / 1000), digitalRead(PIN_REC), digitalRead(PIN_PWR));
  }

  bool blink = now % 1000 < 100;
  digitalWrite(PIN_LED, (rec || pwr || blink) ? HIGH : LOW);
  digitalWrite(ONBOARD_LED, blink ? LOW : HIGH);
  delay(10);
}
