// v5 Wi-Fi sync: joins the home network from SETTINGS.TXT and serves the
// recordings over HTTP until nothing has been fetched for a while.
//
//   GET /                      a plain page with links
//   GET /api/info              {"name","battery","sampleRate","firmware"}
//   GET /api/list              [{"name","size"}]
//   GET /rec/REC0001.WAV       the file; "Range: bytes=N-" resumes
//   GET /rec/REC0001.MRK       its bookmarks
//
// Everything needs HTTP Basic auth: user "recorder", password sync_key.
// Nothing can be changed or deleted over Wi-Fi.
#pragma once

#include <stdint.h>

namespace wifisync {

bool configured();
bool start(uint32_t windowMs);  // false when Wi-Fi isn't set up
void stop();
// Handles one request at most. Returns false once it is time to call stop().
bool loop();
bool active();
bool joined();
const char* detail();           // address, or the file being sent
bool sending();
// Called often during a transfer. Returning true cuts the transfer short.
void setBusyHook(bool (*hook)());

}  // namespace wifisync
