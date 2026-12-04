// Runtime settings: defaults from config.h, overridden by SETTINGS.TXT.
#pragma once

#include "settings_parse.h"

namespace settings {

const Settings& get();
// Reads SETTINGS.TXT from the mounted card, or writes the default file if it
// is missing. Bad lines are logged and skipped. Safe to call again after a
// remount.
void load();

}  // namespace settings
