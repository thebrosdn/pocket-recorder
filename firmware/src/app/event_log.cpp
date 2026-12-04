#include "event_log.h"

#include <Arduino.h>
#include <Preferences.h>
#include <SD.h>
#include <stdarg.h>

#include "config.h"
#include "storage.h"

namespace evlog {
namespace {

uint32_t g_boot = 0;
bool g_cardWritable = true;

void appendToCard(const char* line) {
  if (!g_cardWritable || !storage::mounted()) return;
  File f = SD.open(LOG_PATH, FILE_APPEND);
  if (!f) return;
  bool full = f.size() > LOG_MAX_BYTES;
  f.println(line);
  f.close();
  if (full) {
    SD.remove(LOG_OLD_PATH);
    SD.rename(LOG_PATH, LOG_OLD_PATH);
  }
}

}  // namespace

void begin() {
  Preferences p;
  p.begin("pocketrec", false);
  g_boot = p.getUInt("boots", 0) + 1;
  p.putUInt("boots", g_boot);
  p.end();
}

uint32_t bootNumber() { return g_boot; }

void setCardWritable(bool writable) { g_cardWritable = writable; }

void log(const char* fmt, ...) {
  char msg[192];
  va_list ap;
  va_start(ap, fmt);
  vsnprintf(msg, sizeof msg, fmt, ap);
  va_end(ap);

  char line[224];
  uint32_t ms = millis();
  snprintf(line, sizeof line, "#%lu %lu.%01lus %s", (unsigned long)g_boot,
           (unsigned long)(ms / 1000), (unsigned long)(ms % 1000 / 100), msg);
  Serial.println(line);
  appendToCard(line);
}

}  // namespace evlog
