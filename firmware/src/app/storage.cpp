#include "storage.h"

#include <SD.h>
#include <SPI.h>

#include <algorithm>

#include "config.h"

namespace storage {
namespace {

SPIClass sdSpi(FSPI);
bool g_mounted = false;
uint16_t g_nextIndex = 1;

// Returns the number in "REC1234.WAV", or 0 if the name does not match.
uint16_t parseIndex(const char* name) {
  if (*name == '/') name++;
  if (strncasecmp(name, "REC", 3) != 0) return 0;
  uint32_t n = 0;
  for (int i = 3; i < 7; i++) {
    if (name[i] < '0' || name[i] > '9') return 0;
    n = n * 10 + (name[i] - '0');
  }
  if (strcasecmp(name + 7, ".WAV") != 0) return 0;
  return n;
}

void scanIndex() {
  uint16_t maxIdx = 0;
  File root = SD.open("/");
  if (root) {
    for (File f = root.openNextFile(); f; f = root.openNextFile()) {
      uint16_t n = parseIndex(f.name());
      if (n > maxIdx) maxIdx = n;
    }
  }
  g_nextIndex = maxIdx + 1;
}

void putLe16(uint8_t* p, uint16_t v) {
  p[0] = v;
  p[1] = v >> 8;
}

void putLe32(uint8_t* p, uint32_t v) {
  for (int i = 0; i < 4; i++) p[i] = v >> (8 * i);
}

}  // namespace

bool mount() {
  if (g_mounted) unmount();
  sdSpi.begin(SD_SCK, SD_MISO, SD_MOSI, SD_CS);
  if (!SD.begin(SD_CS, sdSpi, SD_SPI_HZ) || SD.cardType() == CARD_NONE) {
    SD.end();
    Serial.println("[sd] mount failed");
    return false;
  }
  g_mounted = true;
  scanIndex();
  Serial.printf("[sd] mounted, %llu MB, next file REC%04u.WAV\n",
                SD.cardSize() / (1024 * 1024), g_nextIndex);
  return true;
}

void unmount() {
  SD.end();
  g_mounted = false;
}

bool mounted() { return g_mounted; }

bool isRecordingName(const char* name) { return parseIndex(name) != 0; }

std::vector<Entry> listRecordings() {
  std::vector<Entry> out;
  if (!g_mounted) return out;
  File root = SD.open("/");
  if (!root) return out;
  for (File f = root.openNextFile(); f; f = root.openNextFile()) {
    const char* n = f.name();
    if (*n == '/') n++;
    if (f.isDirectory() || !parseIndex(n)) continue;
    Entry e;
    strlcpy(e.name, n, sizeof e.name);
    e.size = f.size();
    out.push_back(e);
  }
  std::sort(out.begin(), out.end(),
            [](const Entry& a, const Entry& b) { return strcasecmp(a.name, b.name) < 0; });
  return out;
}

bool removeRecording(const char* name) {
  if (!g_mounted || !parseIndex(name)) return false;
  char path[20];
  snprintf(path, sizeof path, "/%s", *name == '/' ? name + 1 : name);
  if (!SD.remove(path)) return false;
  char mrk[20];
  markPathFor(path, mrk, sizeof mrk);
  if (SD.exists(mrk)) SD.remove(mrk);  // its bookmarks go with it
  return true;
}

File openRecording(const char* name) {
  if (!g_mounted || !parseIndex(name)) return File();
  char path[20];
  snprintf(path, sizeof path, "/%s", *name == '/' ? name + 1 : name);
  return SD.open(path, FILE_READ);
}

uint64_t totalBytes() { return g_mounted ? SD.totalBytes() : 0; }
uint64_t usedBytes() { return g_mounted ? SD.usedBytes() : 0; }

uint64_t freeBytes() {
  if (!g_mounted) return 0;
  uint64_t total = SD.totalBytes(), used = SD.usedBytes();
  return used < total ? total - used : 0;
}

void markPathFor(const char* wavPath, char* out, size_t outLen) {
  strlcpy(out, wavPath, outLen);
  char* dot = strrchr(out, '.');
  if (dot && size_t(dot - out) + 4 < outLen) strcpy(dot, ".MRK");
}

bool openNextRecording(File& f, char* name, size_t nameLen) {
  if (!g_mounted) return false;
  if (g_nextIndex > 9999) {
    Serial.println("[sd] file numbers exhausted (REC9999)");
    return false;
  }
  snprintf(name, nameLen, "/REC%04u.WAV", g_nextIndex);
  f = SD.open(name, FILE_WRITE);
  if (!f) {
    Serial.printf("[sd] cannot create %s\n", name);
    return false;
  }
  g_nextIndex++;
  return writeWavHeader(f, 0);
}

bool writeWavHeader(File& f, uint32_t dataBytes) {
  const uint16_t channels = 1, bits = 16;
  const uint32_t byteRate = SAMPLE_RATE_HZ * channels * bits / 8;

  uint8_t h[WAV_HEADER_BYTES];
  memcpy(h + 0, "RIFF", 4);
  putLe32(h + 4, 36 + dataBytes);
  memcpy(h + 8, "WAVEfmt ", 8);
  putLe32(h + 16, 16);  // fmt chunk size
  putLe16(h + 20, 1);   // PCM
  putLe16(h + 22, channels);
  putLe32(h + 24, SAMPLE_RATE_HZ);
  putLe32(h + 28, byteRate);
  putLe16(h + 32, channels * bits / 8);
  putLe16(h + 34, bits);
  memcpy(h + 36, "data", 4);
  putLe32(h + 40, dataBytes);

  if (!f.seek(0) || f.write(h, sizeof h) != sizeof h) return false;
  if (!f.seek(WAV_HEADER_BYTES + dataBytes)) return false;
  f.flush();  // fflush + fsync on Arduino-ESP32, commits the FAT entry
  return true;
}

}  // namespace storage
