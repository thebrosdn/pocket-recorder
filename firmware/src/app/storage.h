// microSD mounting, REC####.WAV numbering and the WAV header.
#pragma once

#include <FS.h>

#include <vector>

namespace storage {

struct Entry {
  char name[16];  // "REC0001.WAV", no leading slash
  uint32_t size;
};

bool isRecordingName(const char* name);  // REC####.WAV, with or without "/"
std::vector<Entry> listRecordings();     // sorted by name
bool removeRecording(const char* name);  // refuses anything but REC####.WAV
File openRecording(const char* name);
uint64_t totalBytes();
uint64_t usedBytes();
uint64_t freeBytes();

// "/REC0007.WAV" -> "/REC0007.MRK", the bookmark file for that recording.
void markPathFor(const char* wavPath, char* out, size_t outLen);

bool mount();              // (re)mounts the card and rescans file numbers
void unmount();
bool mounted();

// Opens the next REC####.WAV for writing and writes a placeholder header.
// `name` receives the path, e.g. "/REC0007.WAV".
bool openNextRecording(File& f, char* name, size_t nameLen);

// Rewrites the header for `dataBytes` of PCM, then returns to the end of the
// data and fsyncs, so the file is valid up to this point after a power loss.
bool writeWavHeader(File& f, uint32_t dataBytes);

constexpr uint32_t WAV_HEADER_BYTES = 44;

}  // namespace storage
