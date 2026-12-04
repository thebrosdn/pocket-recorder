// One-line event log: always to USB serial, and appended to SYSTEM.LOG on the
// card when it is mounted and the computer is not using it as a USB drive.
// Each line starts with the boot number and the seconds since boot, because
// the recorder has no clock.
#pragma once

#include <stdint.h>

namespace evlog {

void begin();            // reads and bumps the boot counter in flash
uint32_t bootNumber();
void setCardWritable(bool writable);  // false while USB drive mode owns the card
void log(const char* fmt, ...) __attribute__((format(printf, 1, 2)));

}  // namespace evlog
