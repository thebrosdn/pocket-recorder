// Audio pipeline: ADC (continuous DMA) -> sampler task (DSP) -> PSRAM stream
// buffer -> writer task -> WAV file. SD stalls never block sampling; if the
// stream buffer ever fills, whole blocks are dropped and counted.
#pragma once

#include <FS.h>

namespace recorder {

struct Stats {
  uint32_t dataBytes;       // PCM bytes in the file
  uint32_t droppedSamples;  // lost to a full stream buffer
  float measuredRateHz;     // samples produced per second of wall time
  uint16_t marks;           // bookmarks written to the .MRK file
  bool writeError;
  bool cardFull;            // stopped because the card (or the 4 GB WAV limit) ran out
};

bool begin();  // call once at boot: allocates buffers, ADC handle and tasks
void applyMicGain();

// Takes ownership of an open file whose placeholder header is already written.
// `path` is the WAV path ("/REC0007.WAV"); bookmarks go next to it as .MRK.
// Recording stops itself (failed() turns true) after `maxDataBytes` of PCM.
bool start(File f, const char* path, uint32_t maxDataBytes);
Stats stop();  // drains the buffer, writes the final header, closes the file

// Queues a bookmark at the current position. Returns its time in seconds,
// or a negative value if not recording or the queue is full.
float mark();

float seconds();       // length of the current recording so far
uint16_t markCount();  // bookmarks written so far
int takePeak();        // loudest sample (0..32767) since the last call

bool recording();
bool failed();  // an SD write failed or the card filled up during this recording

}  // namespace recorder
