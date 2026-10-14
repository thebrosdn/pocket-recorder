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
  bool writeError;
};

bool begin();  // call once at boot: allocates buffers, ADC handle and tasks
void applyMicGain();

// Takes ownership of an open file whose placeholder header is already written.
bool start(File f);
Stats stop();  // drains the buffer, writes the final header, closes the file

bool recording();
bool failed();  // an SD write failed during this recording

}  // namespace recorder
