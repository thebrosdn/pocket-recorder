// Text and numbers for the v5 screen, plus the battery curve and the HTTP
// Range parser. Plain C++ so it can be unit tested (firmware/test_native).
#pragma once

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

namespace ui {

// "0:42:17" with hours always shown, so the digits never jump around.
inline void clock(char* out, size_t len, uint32_t seconds) {
  snprintf(out, len, "%lu:%02lu:%02lu", (unsigned long)(seconds / 3600),
           (unsigned long)(seconds / 60 % 60), (unsigned long)(seconds % 60));
}

// Recording time that fits in `bytes`: "45 min left", "9 h left", "372 h left".
inline void roomLeft(char* out, size_t len, uint64_t bytes, uint32_t bytesPerSecond) {
  uint64_t minutes = bytes / bytesPerSecond / 60;
  if (minutes < 120) snprintf(out, len, "%lu min left", (unsigned long)minutes);
  else snprintf(out, len, "%lu h left", (unsigned long)(minutes / 60));
}

// Meter bar length for a peak sample: -48 dBFS is empty, 0 dBFS is full.
// Integer steps of 6 dB with linear interpolation, close enough for a meter.
inline int meter(int peak, int width) {
  if (peak < 128) return 0;
  if (peak > 32767) peak = 32767;
  int octave = 0;
  int v = peak;
  while (v >= 256) {
    v >>= 1;
    octave++;
  }
  int sixteenths = octave * 16 + (peak * 16 / (128 << octave)) - 16;  // 0 .. 128
  int w = sixteenths * width / 127;
  return w > width ? width : w;
}

// Resting LiPo voltage to charge left, for a lightly loaded cell.
inline int lipoPercent(int mv) {
  static const struct { int mv, pct; } CURVE[] = {
      {3300, 0}, {3500, 4}, {3610, 8}, {3690, 14}, {3730, 22}, {3770, 32}, {3800, 42},
      {3840, 52}, {3870, 58}, {3920, 66}, {3980, 74}, {4060, 84}, {4120, 92}, {4180, 100}};
  constexpr int N = sizeof CURVE / sizeof CURVE[0];
  if (mv <= CURVE[0].mv) return 0;
  for (int i = 1; i < N; i++)
    if (mv < CURVE[i].mv)
      return CURVE[i - 1].pct + (mv - CURVE[i - 1].mv) * (CURVE[i].pct - CURVE[i - 1].pct) /
                                    (CURVE[i].mv - CURVE[i - 1].mv);
  return 100;
}

// "bytes=1000-" -> 1000. Only open-ended ranges, which is what resuming a
// download needs. Returns false for anything else or past the end.
inline bool rangeStart(const char* header, uint32_t size, uint32_t& start) {
  if (strncmp(header, "bytes=", 6) != 0) return false;
  const char* p = header + 6;
  if (*p < '0' || *p > '9') return false;
  char* end;
  unsigned long long n = strtoull(p, &end, 10);
  if (strcmp(end, "-") != 0 || n >= size) return false;
  start = uint32_t(n);
  return true;
}

}  // namespace ui
