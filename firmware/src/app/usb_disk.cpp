#include "usb_disk.h"

#include <Arduino.h>

#if CONFIG_TINYUSB_MSC_ENABLED && !ARDUINO_USB_MODE

#include <SD.h>
#include <USB.h>
#include <USBMSC.h>
#include <tusb.h>

#include <atomic>

#include "config.h"

namespace usbdisk {
namespace {

// Constructing the object registers the MSC interface with TinyUSB, so it
// is part of the USB descriptor from power-up. It reports "no medium" until
// start().
USBMSC msc;
std::atomic<bool> g_active{false};
std::atomic<bool> g_ejected{false};
bool g_begun = false;  // msc.begin() is called once; end() + begin() again fails
uint16_t g_sectorSize = 512;

int32_t onRead(uint32_t lba, uint32_t offset, void* buffer, uint32_t bufsize) {
  if (!g_active || offset) return -1;
  auto* p = static_cast<uint8_t*>(buffer);
  for (uint32_t i = 0; i < bufsize / g_sectorSize; i++)
    if (!SD.readRAW(p + i * g_sectorSize, lba + i)) return -1;
  return int32_t(bufsize);
}

int32_t onWrite(uint32_t lba, uint32_t offset, uint8_t* buffer, uint32_t bufsize) {
  if (!g_active || offset) return -1;
  for (uint32_t i = 0; i < bufsize / g_sectorSize; i++)
    if (!SD.writeRAW(buffer + i * g_sectorSize, lba + i)) return -1;
  return int32_t(bufsize);
}

bool onStartStop(uint8_t, bool start, bool loadEject) {
  if (loadEject && !start) g_ejected = true;  // "Eject" in Explorer / Finder
  return true;
}

}  // namespace

bool supported() { return true; }

void begin() {
  msc.vendorID(USB_VENDOR);
  msc.productID(USB_PRODUCT);
  msc.productRevision("1.0");
  msc.onRead(onRead);
  msc.onWrite(onWrite);
  msc.onStartStop(onStartStop);
  msc.mediaPresent(false);
  USB.begin();  // no-op if USB CDC on boot already started it
}

bool hostConnected() {
  bool mounted = tud_mounted() && !tud_suspended();
  if (!tud_mounted()) g_ejected = false;  // unplugged: offer the drive again next time
  return mounted;
}

bool start() {
  if (g_active) return true;
  size_t sectors = SD.numSectors();
  g_sectorSize = SD.sectorSize();
  if (!sectors || !g_sectorSize) return false;
  g_ejected = false;
  if (!g_begun) {
    if (!msc.begin(sectors, g_sectorSize)) return false;
    g_begun = true;
  }
  g_active = true;
  msc.mediaPresent(true);
  return true;
}

void stop() {
  if (!g_active) return;
  // Keep the MSC interface alive and just report "no medium": restarting it
  // with end() + begin() doesn't work within one boot.
  msc.mediaPresent(false);
  g_active = false;
}

bool active() { return g_active; }
bool ejected() { return g_ejected; }

}  // namespace usbdisk

#else  // serial/JTAG USB build: no drive mode

namespace usbdisk {
bool supported() { return false; }
void begin() {}
bool hostConnected() { return false; }
bool start() { return false; }
void stop() {}
bool active() { return false; }
bool ejected() { return false; }
}  // namespace usbdisk

#endif
