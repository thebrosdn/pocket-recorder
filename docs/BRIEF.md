# Pocket AI recorder: project brief for firmware

Owner: Daniel (Melbourne, Australia). Goal: a pocket voice recorder and note taker, similar to a Plaud. Press a button, it records. The audio is transcribed with Whisper and turned into notes by an LLM. This brief gives everything decided so far, so the firmware and companion code can be written without guessing. Items marked VERIFY are unconfirmed and should be tested on the real hardware first.

## 1. What to build

1. Firmware for the ESP32-S3 that records audio to the microSD card as WAV files, with button control, an LED, and deep sleep.
2. A companion script (Python is fine) that takes the WAV files, transcribes them with Whisper, and has an LLM write structured notes (summary, key points, action items).

The ESP32 cannot run Whisper itself. Two ways to move audio off the device:
- Simple: pull the SD card and run the script on a computer.
- Later: the firmware uploads files over Wi-Fi to a small server or API. Do the simple route first.

Use cases: capturing a teacher or speaker across a classroom (a few metres), and also a close conversation. It must not clip on loud close speech.

## 2. Hardware

- Board: Seeed XIAO ESP32S3 Sense (ESP32-S3, 8 MB PSRAM, expansion board with microSD slot, onboard LiPo charger). The Sense expansion board is attached.
- Microphone: external MAX9814 breakout (analog electret mic with automatic gain control), on the 5 pin header J5, behind slits in the top plate. The XIAO's built-in PDM mic (GPIO42 clock, GPIO41 data) is NOT used.
- Storage: microSD on the expansion board.
- Battery: single cell LiPo wired to the XIAO battery pads. The XIAO charges it over USB-C. There is no fuel gauge and no battery voltage divider, so battery level is not readable.
- Optional Qi wireless charging coil feeding 5 V through a 1N5819 diode. No firmware involvement.
- Inputs: two tact buttons, PWR and REC. One status LED with a 470 ohm resistor.
- Custom 2 layer PCB (v4) carries the parts. Case is six layers of 3 mm acrylic. No firmware impact except the mic sits under 3 slits in the top plate.

## 3. Pin map (fixed by the PCB)

| Function | XIAO pin | GPIO | Notes |
|---|---|---|---|
| REC button | D0 | 1 | to GND when pressed, use INPUT_PULLUP, reads LOW when pressed |
| PWR button | D1 | 2 | same wiring. RTC capable, so it can wake from deep sleep |
| MAX9814 GAIN | D2 | 3 | see gain table below |
| MAX9814 A/R | D3 | 4 | leave as a floating input |
| MAX9814 OUT | D4 | 5 | ADC1 channel 4, audio signal |
| Status LED (through R1) | D7 | 44 | HIGH = on |
| microSD SCK | D8 | 7 | on the expansion board |
| microSD MISO | D9 | 8 | |
| microSD MOSI | D10 | 9 | |
| microSD CS | n/a | 21 | VERIFY, see section 8 |

Pins D5 (GPIO6) and D6 (GPIO43) are unused. USB serial uses the native USB port, so GPIO43 and GPIO44 are not needed for the console.

## 4. MAX9814 details

Power: 3V3 from the XIAO. Output is an analog signal biased around half of VDD. Output pin has a DC bias, so subtract the average before saving.

| GAIN pin | Max gain |
|---|---|
| Floating (set the GPIO to INPUT) | 60 dB (default) |
| Tied to GND (set the GPIO to OUTPUT, LOW) | 50 dB |
| Tied to VDD (set the GPIO to OUTPUT, HIGH) | 40 dB |

Start at 60 dB (INPUT) for a classroom. Make it a config constant. Leave the A/R pin floating (default attack/release ratio 1:4000).

## 5. Firmware behaviour

Arduino framework on ESP32 core 3.x, or PlatformIO with espressif32. Board: `seeed_xiao_esp32s3`. Enable PSRAM.

Audio capture:
- ESP-IDF `adc_continuous` driver on ADC1 channel 4, 16 kHz, 12 bit. No `analogRead` loop.
- Attenuation `ADC_ATTEN_DB_12`; average samples if needed.
- DC removal with a one-pole high pass (20 to 50 Hz). Convert to signed 16 bit.
- Optional digital gain and soft limiter, as config values.
- Mono, 16 kHz, 16 bit PCM WAV.
- Sampler task -> stream buffer in PSRAM (64 KB+) -> writer task. SD writes must never block sampling.

Files:
- `REC0001.WAV`, `REC0002.WAV`, ... in SD root; next number found by scanning at boot.
- WAV header with placeholder sizes at start, rewritten at stop and about every 5 seconds.
- `SD.h` or `SdFat`, 20 MHz SPI, FAT32.

Buttons and states:
- REC short press toggles recording.
- PWR hold ~1.5 s enters deep sleep. Short press: status blinks.
- 30 ms debounce.
- Before sleep: stop and close the file, blink once. Wake on PWR LOW (ext0 on GPIO2). Wake is a fresh boot: long blink, then idle.
- Idle timeout ~5 minutes -> deep sleep.
- Wi-Fi and Bluetooth off.

LED patterns:
- Recording: solid on
- Idle: one short blink every 3 seconds
- SD error or card missing: three fast blinks, repeat
- Boot: one long blink

Power: stop the ADC when not recording; CPU at 80 or 160 MHz.

Config: all constants in one `config.h`.

## 6. Companion script

- Input: a folder of WAV files from the SD card.
- Whisper: local `faster-whisper` (`small` or `medium`, auto language). Option for the OpenAI Whisper API.
- Pre-process: normalise volume, optional light noise reduction, split into ~10 minute chunks.
- Notes via the Claude API: title, 3-5 line summary, key points, action items. Save `.md` next to each WAV, keep the raw transcript.
- `index.md` listing all recordings with title and date.
- API keys from environment variables only.

## 7. Suggested order of work

1. Blink test and button test.
2. SD card test; resolve the CS pin question.
3. ADC test: sample MIC_OUT 5 s, print min/max/avg (avg near half scale; moves when speaking).
4. Record a WAV and listen. Tune filter and gain.
5. Button state machine, LED patterns, file numbering.
6. Deep sleep and idle timeout. Measure current if possible.
7. Companion script, end to end test.

## 8. Open items (VERIFY before trusting)

- microSD CS: GPIO21 vs GPIO3 (Seeed docs contradict). Try 21 first. GPIO3 is the mic GAIN pin on this PCB; if the card only works on GPIO3, keep GAIN as input (fixed 60 dB) and report back so the PCB can change.
- GPIO21 is also the XIAO user LED; it may blink during SD access. Harmless.
- ADC quality. Fallback is an INMP441 I2S mic on J5: SCK D2 (GPIO3), WS D3 (GPIO4), SD D4 (GPIO5).
- Mic position under three 14 x 2 mm slits; muffled sound is a hardware fix.
- Battery level not readable; later add a divider to D5 (GPIO6).

## 9. Design files (kept outside this repo)

`pocket_recorder_carrier_v4.kicad_pcb`, `BUILD_SHEET_v4.md`, `generate_pcb_v4.py`, `laser_cut_sheet_v4.svg`, `BUILD_SHEET_case_v5.md`, `generate_case_v4.py`.
