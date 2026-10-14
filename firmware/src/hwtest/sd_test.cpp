// Step 2: microSD check. Resolves the chip-select question (GPIO21 vs GPIO3)
// and measures write speed and worst-case write stall, which sizes the
// recorder's stream buffer. Results are printed on the serial monitor.
#include <Arduino.h>
#include <SD.h>
#include <SPI.h>

#include "config.h"

namespace {

SPIClass sdSpi(FSPI);

bool tryCs(uint8_t cs) {
  Serial.printf("\n--- trying CS = GPIO%u ---\n", cs);
  sdSpi.end();
  sdSpi.begin(SD_SCK, SD_MISO, SD_MOSI, cs);
  if (!SD.begin(cs, sdSpi, SD_SPI_HZ)) {
    Serial.println("mount failed");
    SD.end();
    return false;
  }
  const char* types[] = {"none", "MMC", "SD", "SDHC", "unknown"};
  uint8_t t = SD.cardType();
  Serial.printf("mounted: type %s, size %llu MB\n", types[t < 4 ? t : 4],
                SD.cardSize() / (1024 * 1024));
  return t != CARD_NONE;
}

void readWriteTest() {
  const char* msg = "pocket recorder sd test";
  File f = SD.open("/SDTEST.TXT", FILE_WRITE);
  if (!f) {
    Serial.println("FAIL: cannot create file");
    return;
  }
  f.print(msg);
  f.close();
  f = SD.open("/SDTEST.TXT");
  String back = f.readString();
  f.close();
  SD.remove("/SDTEST.TXT");
  Serial.printf("read back: %s\n", back == msg ? "OK" : "MISMATCH");
}

void speedTest() {
  const size_t chunk = 16 * 1024, total = 2 * 1024 * 1024;
  uint8_t* buf = (uint8_t*)malloc(chunk);
  memset(buf, 0x55, chunk);
  File f = SD.open("/SPEED.BIN", FILE_WRITE);
  uint32_t worst = 0, t0 = millis();
  for (size_t done = 0; done < total; done += chunk) {
    uint32_t c0 = millis();
    f.write(buf, chunk);
    worst = max(worst, millis() - c0);
  }
  f.close();
  uint32_t ms = millis() - t0;
  SD.remove("/SPEED.BIN");
  free(buf);
  Serial.printf("write speed %.0f KB/s (recording needs 32 KB/s), worst 16 KB write %u ms\n",
                total / 1024.0f / (ms / 1000.0f), (unsigned)worst);
}

}  // namespace

void setup() {
  Serial.begin(SERIAL_BAUD);
  delay(3000);  // time to open the serial monitor
  pinMode(MIC_GAIN, INPUT);  // GPIO3 is also a CS candidate; keep it undriven

  const uint8_t candidates[] = {21, 3};
  for (uint8_t cs : candidates) {
    if (tryCs(cs)) {
      readWriteTest();
      speedTest();
      Serial.printf("\nRESULT: card works with CS = GPIO%u%s\n", cs,
                    cs == SD_CS ? " (matches config.h)" : " -- update SD_CS in config.h");
      if (cs == MIC_GAIN) Serial.println("NOTE: collides with MIC_GAIN; gain fixed at 60 dB, PCB change needed");
      return;
    }
  }
  Serial.println("\nRESULT: no CS worked. Check the card is inserted and FAT32 formatted.");
}

void loop() { delay(1000); }
