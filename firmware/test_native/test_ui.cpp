// Host-side tests for the v5 screen text, meter, battery curve and Range parser.
#include "ui_format.h"

static int failures = 0;
#define CHECK(c)                                          \
  do {                                                    \
    if (!(c)) {                                           \
      printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); \
      failures++;                                         \
    }                                                     \
  } while (0)

int main() {
  char s[32];
  ui::clock(s, sizeof s, 0);
  CHECK(!strcmp(s, "0:00:00"));
  ui::clock(s, sizeof s, 2537);
  CHECK(!strcmp(s, "0:42:17"));
  ui::clock(s, sizeof s, 36000 + 59);
  CHECK(!strcmp(s, "10:00:59"));

  ui::roomLeft(s, sizeof s, 32000ull * 60 * 45, 32000);
  CHECK(!strcmp(s, "45 min left"));
  ui::roomLeft(s, sizeof s, 32ull << 30, 32000);
  CHECK(!strcmp(s, "298 h left"));

  CHECK(ui::meter(0, 124) == 0 && ui::meter(127, 124) == 0);
  CHECK(ui::meter(32767, 124) == 124 && ui::meter(99999, 124) == 124);
  for (int p = 1; p < 32768; p++) CHECK(ui::meter(p, 124) >= ui::meter(p - 1, 124));

  CHECK(ui::lipoPercent(3000) == 0 && ui::lipoPercent(3300) == 0);
  CHECK(ui::lipoPercent(4180) == 100 && ui::lipoPercent(4500) == 100);
  CHECK(ui::lipoPercent(3830) >= 45 && ui::lipoPercent(3830) <= 55);
  for (int mv = 3000; mv < 4300; mv++) CHECK(ui::lipoPercent(mv + 1) >= ui::lipoPercent(mv));

  uint32_t from = 7;
  CHECK(ui::rangeStart("bytes=0-", 100, from) && from == 0);
  CHECK(ui::rangeStart("bytes=99-", 100, from) && from == 99);
  CHECK(!ui::rangeStart("bytes=100-", 100, from));
  CHECK(!ui::rangeStart("", 100, from));
  CHECK(!ui::rangeStart("bytes=-5", 100, from));
  CHECK(!ui::rangeStart("bytes=1-5", 100, from));
  CHECK(!ui::rangeStart("bytes=1-,3-", 100, from));
  CHECK(!ui::rangeStart("bytes=99999999999999999999999-", 100, from));

  printf(failures ? "%d FAILED\n" : "all ui tests passed\n", failures);
  return failures ? 1 : 0;
}
