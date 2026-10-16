// Wi-Fi sync mode: the recorder becomes an access point with a captive
// portal. Joining it pops up the recorder's page, which lists recordings and
// downloads them as one ZIP (or individually), and can delete them.
#pragma once

#include <stdint.h>

namespace wifisync {

bool start();  // needs a mounted card
void stop();
bool active();
void loop();   // call often while active
uint32_t lastRequestMs();

// Called repeatedly during long downloads, which block loop(). Keep it light
// (the LED update is the intended use).
void setBusyHook(void (*hook)());

}  // namespace wifisync
