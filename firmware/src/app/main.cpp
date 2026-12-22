// PocketRecorder firmware: the "OS" that runs the recorder.
//
//   REC tap          idle: start recording / recording: stop and save
//   PWR tap          idle: retries a missing card
//                    recording: drop a bookmark (REC####.MRK)
//   PWR hold 1.5 s   save anything in progress, then deep sleep
//   REC or PWR       while asleep: wake to idle (long blink)
//   idle timeout     deep sleep (SETTINGS.TXT idle_sleep_minutes)
//   computer         idle + plugged into a computer: the card becomes a USB
//                    drive until it is ejected or unplugged (TinyUSB build)
//
// The v5 board (BOARD_V5) has a screen instead of the LED, and Wi-Fi sync:
//   any tap, dark screen   only lights the screen, so a knock in a pocket can't
//                          stop a recording (PWR still drops its bookmark)
//   PWR tap, idle          Wi-Fi sync on / off
//   plugged in to charge   Wi-Fi sync on for ten minutes, also from sleep
//   recording stopped      Wi-Fi sync on for two minutes, if it is set up
//
// Everything runs from loop() except audio: the sampler and writer tasks in
// recorder.cpp move samples to the card without ever waiting on loop().
#include <Arduino.h>
#include <driver/rtc_io.h>
#include <esp_sleep.h>

#include "battery_est.h"
#include "button.h"
#include "config.h"
#include "led.h"
#include "recorder.h"
#include "settings.h"
#include "storage.h"
#include "event_log.h"
#include "usb_disk.h"
#ifdef BOARD_V5
#include "screen.h"
#include "ui_format.h"
#include "wifi_sync.h"
#endif

namespace {

StatusLed led;
Button recBtn, pwrBtn;
bool g_sdOk = false;
bool g_cardFull = false;
bool g_recorderOk = false;
uint32_t g_lastActivity = 0;
char g_recPath[20];

constexpr uint64_t WAKE_PINS_MASK = (1ULL << PIN_REC) | (1ULL << PIN_PWR);

// Button events wait here until loop() acts on them.
bool g_recTap = false, g_pwrTap = false, g_pwrHold = false;

bool take(bool& ev) {
  bool v = ev;
  ev = false;
  return v;
}

void notify(const char* text) {
#ifdef BOARD_V5
  screen::toast(text, millis());
#endif
  (void)text;
}

void refuse(const char* why) {
  led.flash(2, LED_REFUSE_ON_MS, LED_REFUSE_OFF_MS);
  notify(why);
}

#ifdef BOARD_V5
bool g_pwrWokeScreen = false;
uint64_t g_freeBytes = 0;  // cached: asking the card on every redraw would be slow

// Lights the screen. True if it was dark, so the press did its job already.
bool wakesScreen(uint32_t now) {
  bool dark = screen::present() && !screen::lit();
  if (dark) recorder::takePeak();  // forget peaks from while nobody was looking
  screen::wake(now);
  return dark;
}

bool g_plugged = false;      // USB power, from a computer or a wall charger
bool g_syncPending = false;  // plugged in: sync once PLUG_SETTLE_MS have passed
uint32_t g_pluggedAt = 0;

int vbatPinMv() {
  uint32_t sum = 0;
  for (int i = 0; i < 16; i++) sum += analogReadMilliVolts(PIN_VBAT);
  return sum / 16;
}

bool usbPower() { return vbatPinMv() > VBUS_PRESENT_MV; }

// The mic has the ADC while recording, so a cable plugged in then is noticed
// when the recording stops.
void checkCharger(uint32_t now) {
  static uint32_t last = 0;
  static bool previous = false;
  if (recorder::recording() || now - last < PLUG_CHECK_MS) return;
  last = now;
  bool power = usbPower();
  bool steady = power == previous;  // two readings in a row must agree
  previous = power;
  if (!steady || power == g_plugged) return;
  g_plugged = g_syncPending = power;
  g_pluggedAt = g_lastActivity = now;
  evlog::log(power ? "usb power on" : "usb power off");
  if (power) notify("Charging");
}

void readBattery(uint32_t now, bool force) {
  static uint32_t last = 0;
  static bool known = false;
  if (recorder::recording() || g_plugged || (!force && known && now - last < VBAT_READ_MS)) return;
  last = now;
  int pin = vbatPinMv();
  if (pin > VBUS_PRESENT_MV) return;  // just plugged in
  int mv = int(pin * VBAT_DIVIDER);
  if (mv < 2500 || mv > 4600) return;  // not a battery: keep the last good figure
  int pct = ui::lipoPercent(mv);
  if (known && abs(pct - battery_est::percent()) < 2) return;  // ignore jitter
  known = true;
  battery_est::setMeasured(pct);
}

void drawScreen(uint32_t now) {
  screen::update(now);
  if (!screen::due(now)) return;
  screen::View v;
  v.batteryPercent = battery_est::percent();
  v.charging = g_plugged;
  v.freeBytes = g_freeBytes;
  v.detail = wifisync::detail();
  if (recorder::recording()) {
    v.mode = screen::RECORDING;
    v.seconds = uint32_t(recorder::seconds());
    v.marks = recorder::markCount();
    v.peak = recorder::takePeak();
    uint64_t used = uint64_t(v.seconds) * SAMPLE_RATE_HZ * 2;
    v.freeBytes = used < g_freeBytes ? g_freeBytes - used : 0;
  } else if (usbdisk::active()) {
    v.mode = screen::USB_DRIVE;
  } else if (wifisync::active()) {
    v.mode = wifisync::sending() ? screen::WIFI_SENDING
             : wifisync::joined() ? screen::WIFI_READY : screen::WIFI_JOINING;
  } else {
    v.mode = !g_sdOk ? screen::NO_CARD : g_cardFull ? screen::CARD_FULL : screen::IDLE;
  }
  screen::draw(v, now);
}
#endif

void pollButtons(uint32_t now) {
  recBtn.update(now);
  pwrBtn.update(now);
  bool rec = recBtn.pressed(), pwrDown = pwrBtn.pressed(), pwrUp = pwrBtn.shortPress();
#ifdef BOARD_V5
  if (rec && wakesScreen(now)) rec = false;
  if (pwrDown) g_pwrWokeScreen = wakesScreen(now);
  if (pwrUp && g_pwrWokeScreen && !recorder::recording()) pwrUp = false;
  if (rec || pwrDown || pwrUp) g_lastActivity = now;
#endif
  (void)pwrDown;
  g_recTap |= rec;
  g_pwrTap |= pwrUp;
  g_pwrHold |= pwrBtn.longPress();
}

// (Re)mounts the card and reloads everything that lives on it.
bool mountCard() {
  g_sdOk = storage::mount();
  g_cardFull = false;
  if (g_sdOk) {
    settings::load();
    recorder::applyMicGain();
#ifdef BOARD_V5
    g_freeBytes = storage::freeBytes();
#endif
  }
  return g_sdOk;
}

uint32_t idleTimeoutMs() {
  return uint32_t(settings::get().idleSleepMinutes) * 60UL * 1000UL;  // 0 = never
}

void startRecording() {
  if (!g_recorderOk) return refuse("Audio fault");
  if (!storage::mounted() && !mountCard()) return refuse("No card");

  uint64_t free = storage::freeBytes();
  if (free <= CARD_RESERVE_BYTES + storage::WAV_HEADER_BYTES) {
    g_cardFull = true;
    evlog::log("rec refused: card full (%llu KB free)", free / 1024);
    return refuse("Card full");
  }
  uint64_t room = free - CARD_RESERVE_BYTES - storage::WAV_HEADER_BYTES;
  uint32_t maxData = room < MAX_RECORDING_BYTES ? uint32_t(room) : MAX_RECORDING_BYTES;

  File f;
  if (!storage::openNextRecording(f, g_recPath, sizeof g_recPath)) {
    storage::unmount();
    g_sdOk = false;
    evlog::log("rec refused: cannot create file");
    return;
  }
  g_sdOk = true;
#ifdef BOARD_V5
  g_freeBytes = free > CARD_RESERVE_BYTES ? free - CARD_RESERVE_BYTES : 0;
  recorder::takePeak();
#endif
  setCpuFrequencyMhz(CPU_MHZ_RECORDING);
  recorder::start(f, g_recPath, maxData);
  evlog::log("rec start %s (room for %lu min)", g_recPath + 1,
              (unsigned long)(maxData / 2 / SAMPLE_RATE_HZ / 60));
}

void stopRecording() {
  recorder::Stats s = recorder::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  evlog::log("rec stop %s: %.1f s, %u marks, %u dropped, %.1f Hz%s%s", g_recPath + 1,
              s.dataBytes / 2.0f / SAMPLE_RATE_HZ, s.marks, (unsigned)s.droppedSamples,
              s.measuredRateHz, s.cardFull ? ", CARD FULL" : "",
              s.writeError ? ", WRITE ERROR" : "");
  if (s.cardFull) g_cardFull = true;
#ifdef BOARD_V5
  g_freeBytes = storage::freeBytes();
  notify(s.writeError ? "Card error" : "Saved");
#endif
  if (s.writeError) {
    storage::unmount();
    g_sdOk = false;
  }
}

#ifdef BOARD_V5
void startWifi(uint32_t windowMs) {
  if (!g_sdOk && !mountCard()) return;
  setCpuFrequencyMhz(CPU_MHZ_WIFI);  // the radio needs at least 80 MHz
  if (wifisync::start(windowMs)) return evlog::log("wifi on");
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
}

void stopWifi() {
  if (!wifisync::active()) return;
  wifisync::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  evlog::log("wifi off");
}
#endif

// A failed start is retried at most every USB_RETRY_MS and logged once per
// plug-in, so it can't hammer the card (it once wrote ~50 log lines a second).
uint32_t g_usbRetryAt = 0;
bool g_usbFailLogged = false;

void startUsbDrive(uint32_t now) {
  if (int32_t(now - g_usbRetryAt) < 0) return;
  if (!g_usbFailLogged) {
    // Last writes before the computer owns the card.
    if (battery_est::writeStatusFile())
      evlog::log("battery ~%d%% (%.0f mAh), ~%lu min of recording left (estimate)",
                 battery_est::percent(), battery_est::mahLeft(),
                 (unsigned long)battery_est::recordMinutesLeft());
    evlog::log("usb drive on");
  }
  evlog::setCardWritable(false);
  if (!usbdisk::start()) {
    evlog::setCardWritable(true);
    if (!g_usbFailLogged) evlog::log("usb drive failed to start, retrying every %u s",
                                     unsigned(USB_RETRY_MS / 1000));
    g_usbFailLogged = true;
    g_usbRetryAt = now + USB_RETRY_MS;
    return;
  }
  g_usbFailLogged = false;
  setCpuFrequencyMhz(CPU_MHZ_USB);
}

void stopUsbDrive() {
  if (!usbdisk::active()) return;
  usbdisk::stop();
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  evlog::setCardWritable(true);
  // The computer may have added, deleted or edited files: remount to see them.
  mountCard();
  evlog::log("usb drive off%s", g_sdOk ? "" : ", card missing");
}

// Sets the wake sources and sleeps. Everything else must be off already.
[[noreturn]] void deepSleep() {
  // Either button wakes. The pull-ups live in the RTC domain, so keep it powered.
  esp_sleep_pd_config(ESP_PD_DOMAIN_RTC_PERIPH, ESP_PD_OPTION_ON);
  for (gpio_num_t pin : {(gpio_num_t)PIN_REC, (gpio_num_t)PIN_PWR}) {
    rtc_gpio_init(pin);
    rtc_gpio_set_direction(pin, RTC_GPIO_MODE_INPUT_ONLY);
    rtc_gpio_pullup_en(pin);
    rtc_gpio_pulldown_dis(pin);
  }
  esp_sleep_enable_ext1_wakeup(WAKE_PINS_MASK, ESP_EXT1_WAKEUP_ANY_LOW);
#ifdef BOARD_V5
  // Plugging in wakes it too. If it is plugged in already, wake on unplugging
  // instead; setup() then goes straight back to sleep, ready for the next time.
  bool power = usbPower();
  gpio_num_t pin = (gpio_num_t)PIN_VBAT;
  rtc_gpio_init(pin);
  rtc_gpio_set_direction(pin, RTC_GPIO_MODE_INPUT_ONLY);
  rtc_gpio_pullup_dis(pin);
  rtc_gpio_pulldown_dis(pin);
  esp_sleep_enable_ext0_wakeup(pin, power ? 0 : 1);
#endif
  Serial.flush();
  esp_deep_sleep_start();
}

[[noreturn]] void goToSleep(const char* why) {
  if (recorder::recording()) stopRecording();
#ifdef BOARD_V5
  stopWifi();
#endif
  stopUsbDrive();
  evlog::log("sleep (%s)", why);
  storage::unmount();

  led.setMode(StatusLed::OFF);
  led.update(millis());
  led.blinkBlocking(LED_SLEEP_MS);
#ifdef BOARD_V5
  screen::sleep();
  pinMode(MIC_GAIN, INPUT);          // never feed the mic through its gain pin
  digitalWrite(PIN_MIC_POWER, LOW);  // the pin floats in deep sleep: mic stays off
#endif

  // A held button would wake the chip straight away.
  while (digitalRead(PIN_PWR) == LOW || digitalRead(PIN_REC) == LOW) delay(10);
  delay(DEBOUNCE_MS);

  battery_est::beforeSleep();
  deepSleep();
}

const char* wakeReason() {
  uint32_t causes = esp_sleep_get_wakeup_causes();
  if (causes & BIT(ESP_SLEEP_WAKEUP_EXT1)) {
    uint64_t pins = esp_sleep_get_ext1_wakeup_status();
    return pins & (1ULL << PIN_REC) ? "REC" : "PWR";
  }
#ifdef BOARD_V5
  if (causes & BIT(ESP_SLEEP_WAKEUP_EXT0)) return "charger";
#else
  if (causes & BIT(ESP_SLEEP_WAKEUP_EXT0)) return "PWR";
#endif
  return causes ? "other" : "power on or reset";
}

void updateLed(uint32_t now) {
  if (recorder::recording()) {
    led.setMode(StatusLed::SOLID);
  } else if (usbdisk::active()) {
    led.setMode(StatusLed::USB_DRIVE);
  } else {
    led.setMode(g_sdOk && !g_cardFull ? StatusLed::IDLE : StatusLed::SD_ERROR);
  }
  led.update(now);
}

}  // namespace

void setup() {
  Serial.begin(SERIAL_BAUD);
  Serial.setTxTimeoutMs(0);  // never stall when no terminal is listening
  setCpuFrequencyMhz(CPU_MHZ_IDLE);
  // The radio stays off, except for Wi-Fi sync on v5.
#ifdef BOARD_V5
  rtc_gpio_deinit((gpio_num_t)PIN_VBAT);
  analogSetPinAttenuation(PIN_VBAT, ADC_2_5db);  // finest range for 0.5 to 0.8 V
  if ((esp_sleep_get_wakeup_causes() & BIT(ESP_SLEEP_WAKEUP_EXT0)) && !usbPower())
    deepSleep();  // only unplugged: nothing to do
  pinMode(PIN_MIC_POWER, OUTPUT);
  digitalWrite(PIN_MIC_POWER, HIGH);
  bool haveScreen = screen::begin();
#endif

  // Back to normal GPIOs after a deep sleep wake.
  rtc_gpio_deinit((gpio_num_t)PIN_REC);
  rtc_gpio_deinit((gpio_num_t)PIN_PWR);
  led.begin(PIN_LED);
  recBtn.begin(PIN_REC, 0);
  pwrBtn.begin(PIN_PWR, PWR_HOLD_SLEEP_MS);
  usbdisk::begin();

  led.blinkBlocking(LED_BOOT_MS);
  evlog::begin();

  g_recorderOk = recorder::begin();
  mountCard();  // also loads SETTINGS.TXT and sets the mic gain
  evlog::log("boot, woke by %s, card %s, firmware " __DATE__, wakeReason(),
              g_sdOk ? "ok" : "MISSING");
  if (!g_recorderOk) evlog::log("audio init FAILED (PSRAM or ADC)");
  battery_est::begin();  // after SETTINGS.TXT: it holds the battery size
  evlog::log("battery ~%d%% (estimate)", battery_est::percent());
#ifdef BOARD_V5
  readBattery(millis(), true);
  evlog::log("battery measured %d%%, screen %s", battery_est::percent(), haveScreen ? "ok" : "NOT FOUND");
  // During a transfer: keep the buttons and screen alive; a press cuts it short.
  wifisync::setBusyHook([] {
    uint32_t now = millis();
    pollButtons(now);
    drawScreen(now);
    return g_recTap || g_pwrTap || g_pwrHold;
  });
#endif
  g_lastActivity = millis();
}

void loop() {
  uint32_t now = millis();
  pollButtons(now);

  // ---- buttons
  if (take(g_pwrHold)) goToSleep("PWR held");

  if (take(g_recTap)) {
    g_lastActivity = now;
    if (recorder::recording()) {
      stopRecording();
#ifdef BOARD_V5
      if (!usbdisk::hostConnected() && wifisync::configured()) startWifi(WIFI_AUTO_WINDOW_MS);
#endif
    } else if (usbdisk::active()) {
      refuse("Eject USB first");  // the computer owns the card
    } else if (g_cardFull) {
      refuse("Card full");
    } else {
#ifdef BOARD_V5
      stopWifi();
      readBattery(now, true);
#endif
      startRecording();
    }
  }

  if (take(g_pwrTap)) {
    g_lastActivity = now;
    if (recorder::recording()) {
      float t = recorder::mark();
      if (t >= 0) {
        led.flash(1, 0, LED_MARK_OFF_MS);
        Serial.printf("[rec] bookmark at %.1f s\n", t);
        notify("Bookmark saved");
      } else {
        refuse("Not saved");
      }
    } else if (usbdisk::active()) {
      refuse("Eject USB first");
    } else if (!g_sdOk) {
      mountCard();  // the error pattern keeps showing if it is still missing
#ifdef BOARD_V5
    } else if (wifisync::active()) {
      stopWifi();
    } else if (!wifisync::configured()) {
      refuse("Wi-Fi not set up");
    } else {
      startWifi(WIFI_MANUAL_WINDOW_MS);
#endif
    }
  }

  // ---- recording
  if (recorder::recording() && recorder::failed()) stopRecording();
  if (recorder::recording()) g_lastActivity = now;

#ifdef BOARD_V5
  // ---- plugged in to charge: sync, unless a computer gets the USB drive
  checkCharger(now);
  if (g_syncPending && !recorder::recording() && now - g_pluggedAt >= PLUG_SETTLE_MS) {
    g_syncPending = false;
    bool drive = usbdisk::active() || (usbdisk::hostConnected() && settings::get().usbDrive);
    if (!drive && wifisync::configured()) startWifi(WIFI_CHARGE_WINDOW_MS);
  }

  // ---- Wi-Fi sync; a computer on the cable takes over from it
  if (wifisync::active()) {
    bool usbTakesOver = usbdisk::hostConnected() && !usbdisk::ejected() && settings::get().usbDrive;
    if (usbTakesOver || !wifisync::loop()) stopWifi();
    now = millis();  // a download may have kept loop() busy for minutes
    g_lastActivity = now;
  }
#endif

  // ---- USB drive
  bool host = usbdisk::hostConnected();  // call every pass: it also clears the eject latch
  if (!host) {
    g_usbFailLogged = false;  // next plug-in starts fresh
    g_usbRetryAt = now;
  }
  if (usbdisk::active()) {
    if (!host || usbdisk::ejected()) stopUsbDrive();
    g_lastActivity = now;
  } else if (host && !usbdisk::ejected() && usbdisk::supported() && settings::get().usbDrive &&
             g_sdOk && !recorder::recording()) {
    startUsbDrive(now);
  }

  // ---- battery estimate (a computer on the cable charges the LiPo)
  bool charging = host;
#ifdef BOARD_V5
  charging |= g_plugged;
#endif
  battery_est::update(recorder::recording() ? battery_est::RECORDING
                      : charging            ? battery_est::CHARGING
                                            : battery_est::IDLE);

  // ---- idle sleep
  uint32_t timeout = idleTimeoutMs();
  if (timeout && now - g_lastActivity >= timeout) goToSleep("idle");

  updateLed(now);
#ifdef BOARD_V5
  readBattery(now, false);
  drawScreen(now);
#endif
  delay(5);
}
