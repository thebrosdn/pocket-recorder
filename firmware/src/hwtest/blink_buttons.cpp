// Step 1: LED and button check.
// LED blinks once a second. While REC or PWR is held the LED stays on.
// Button changes are printed on the serial monitor.
#include <Arduino.h>

#include "config.h"

void setup() {
  Serial.begin(SERIAL_BAUD);
  pinMode(PIN_LED, OUTPUT);
  pinMode(PIN_REC, INPUT_PULLUP);
  pinMode(PIN_PWR, INPUT_PULLUP);
}

void loop() {
  static bool lastRec = false, lastPwr = false;
  bool rec = digitalRead(PIN_REC) == LOW;
  bool pwr = digitalRead(PIN_PWR) == LOW;
  if (rec != lastRec) Serial.printf("REC %s\n", rec ? "pressed" : "released");
  if (pwr != lastPwr) Serial.printf("PWR %s\n", pwr ? "pressed" : "released");
  lastRec = rec;
  lastPwr = pwr;

  bool blink = millis() % 1000 < 100;
  digitalWrite(PIN_LED, (rec || pwr || blink) ? HIGH : LOW);
  delay(10);
}
