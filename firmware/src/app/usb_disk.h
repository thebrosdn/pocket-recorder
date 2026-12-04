// USB drive mode: the microSD card shown to a computer as a removable drive.
//
// Only in the TinyUSB build (ARDUINO_USB_MODE=0, env `recorder`). In the
// serial/JTAG build every call is a harmless no-op and supported() is false.
//
// The computer and the recorder must never use the card's file system at the
// same time, so the app only calls start() while idle, and stops all of its
// own card access (recording, Wi-Fi, log writes) until stop().
#pragma once

namespace usbdisk {

bool supported();
void begin();          // once at boot, before USB enumerates if possible
bool hostConnected();  // a computer has configured the USB device (not just a charger)
bool start();          // needs a mounted card; presents it to the host
void stop();           // takes the card back; the caller must remount it
bool active();
// The computer ejected the drive since start(). Stays true until the cable is
// unplugged, so the recorder doesn't immediately offer the drive again.
bool ejected();

}  // namespace usbdisk
