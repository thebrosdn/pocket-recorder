# Pocket recorder

Pocket voice recorder and note taker on a Seeed XIAO ESP32S3 Sense with a MAX9814 mic.
Press REC and it records 16 kHz mono WAV to microSD. Plug it into a computer and the card
shows up as a USB drive. The PocketRec desktop app imports the recordings from there and
turns them into notes; the phone web app and a Python script can do the same.

The full hardware brief is in [docs/BRIEF.md](docs/BRIEF.md).

```
firmware/    PlatformIO project (Arduino core 3.x)
  include/config.h     every pin, gain, filter, timeout and LED constant
  src/app/             the recorder firmware
  src/hwtest/          bring-up sketches for the first three steps
webapp/      phone app (Vite + TypeScript, installable to the Home Screen)
companion/   notes.py: WAV -> transcript -> notes on a computer
docs/        project brief
```

## Firmware

Install PlatformIO (`pip install platformio`), then from `firmware/`:

| Step | Command | What to check |
|---|---|---|
| 1. LED + buttons | `pio run -e test_blink -t upload` | LED blinks; held button keeps it lit; presses print on serial |
| 2. microSD | `pio run -e test_sd -t upload` | Prints which CS pin works (21 or 3) and write speed |
| 3. Mic | `pio run -e test_adc -t upload` | Average sits steady; peak-to-peak swings when you talk |
| 4+. Recorder | `pio run -e recorder -t upload` | Record, plug into the computer, listen |

Watch serial output with `pio device monitor`. If a board won't take an upload, hold BOOT
while plugging in USB.

`recorder` uses the ESP32-S3's full USB mode so the card can show up as a USB drive.
`recorder_serial` is the same firmware on the simpler USB port, without drive mode. Use it
if drive mode ever gives trouble. Every push builds all of these on GitHub (the
**firmware** workflow), and the `recorder` images can be downloaded from the run.

### Using it

| Action | Result |
|---|---|
| REC press | start / stop recording (LED solid while recording) |
| PWR short press while recording | bookmark (LED flicks off briefly) |
| PWR short press while idle | retries the SD card if it was missing |
| PWR hold 1.5 s | stop recording if needed, one blink, deep sleep |
| REC or PWR while asleep | wake to idle (long blink at boot) |
| 5 min idle | deep sleep |
| plug into a computer while idle | the card appears as a USB drive until you eject it |

| LED | Meaning |
|---|---|
| one long blink | booting |
| short blink every 3 s | idle, ready |
| solid | recording |
| brief flick off while solid | bookmark saved |
| 1 s on, 1 s off | USB drive mode |
| two quick blinks, once | button refused (card full, or the computer has the card) |
| three fast blinks, repeating | SD card missing, failed or full |

### Files on the card

| File | What it holds |
|---|---|
| `REC0001.WAV`, ... | recordings, 16 kHz 16-bit mono |
| `REC0001.MRK` | bookmarks for that recording, one time in seconds per line |
| `SETTINGS.TXT` | settings, written with defaults on first boot (below) |
| `STATUS.TXT` | battery estimate, written each time you plug into a computer |
| `SYSTEM.LOG` | boots, recordings, errors, sleep; rolls over to `SYSTEM.OLD` at 256 KB |

`SETTINGS.TXT` is plain `name = value` lines, read each time the recorder wakes or the card
is remounted. Bad lines are skipped and noted in `SYSTEM.LOG`.

| Setting | Default | Values |
|---|---|---|
| `mic_gain` | 60 | 40, 50 or 60 dB (MAX9814 maximum gain) |
| `digital_gain` | 1.0 | 0.25 to 16 |
| `bass_boost` | 4 | 0 to 12 dB below ~220 Hz (less thin sound) |
| `idle_sleep_minutes` | 5 | 0 (never) to 240 |
| `usb_drive` | yes | yes or no |
| `battery_mah` | 1250 | 100 to 10000 (LiPo size, for the battery estimate) |

### Battery estimate

The board can't measure its battery, so the firmware counts charge instead: typical
currents for recording, idle and sleep, and charge added while plugged into a computer.
Each time you plug in, it writes the estimate to `STATUS.TXT` (and `SYSTEM.LOG`), and the
desktop app shows it. It drifts over time; a full charge from a computer pulls it back to
100%. Charging from a wall plug isn't counted, because the recorder can't tell.

### USB drive mode

When the recorder is idle and a computer (not just a charger) is on the other end of the
cable, the card shows up as a drive. Recording is refused meanwhile, because two
things writing to one card would corrupt it. Eject the drive in Explorer or Finder (or
unplug) and the recorder takes the card back, rereading it so deletions and settings
changes take effect. If you plug in while recording, the drive appears once you stop.

The recorder has no Wi-Fi: the radio is never switched on, which saves battery. The
USB drive is the only way to get recordings off it (or take the card out).

Files are `REC0001.WAV`, `REC0002.WAV`, ... in the card root. The header is rewritten every
5 s, so a dead battery loses at most the last few seconds. The companion script also reads
files whose header was never finalised.

### How recording works

The continuous ADC driver samples GPIO5 at 64 kHz. A sampler task low-pass filters (48-tap FIR at 7 kHz) and
decimates to 16 kHz, adds a gentle bass shelf, removes the DC bias with a 30 Hz high pass, applies the optional digital
gain, and soft-limits peaks above 24000 so loud close speech never hard-clips. Samples go
through a 256 KB stream buffer in PSRAM (about 8 s of audio) to a writer task that writes
16 KB blocks to the card. A slow SD write can't stall sampling; if the buffer ever
overflows, the dropped samples are counted and printed when recording stops.

## Phone app

`webapp/` is a static web app with no server of its own. Recordings, transcripts and
notes are kept in the phone's browser storage (IndexedDB), and audio is sent only to
OpenAI (Whisper) and notes requests only to Anthropic, using your own keys entered in
Settings.

```bash
cd webapp
npm install
npm run dev
```

`npm run build` writes the static site to `webapp/dist/`, which can be hosted anywhere.
Open it in Safari and use **Share → Add to Home Screen**. Safari can clear storage for
websites you haven't visited in a while, but Home Screen apps keep it.

- Import takes WAV files (or a ZIP of them) and skips anything already imported.
- Each recording is sent to Whisper in ~10 minute parts (split at quiet points and
  volume-normalised), then the transcript goes to Claude (`claude-opus-5-5`) for a title,
  summary, key points and action items.
- Keep the app open while it works. It keeps the screen awake so iOS doesn't pause it.
- Notes can be copied as Markdown or shared. Tap a transcript timestamp to play from there.

## Companion script

```bash
cd companion
pip install -r requirements.txt
```

```bash
python notes.py E:\ --archive "%USERPROFILE%\Recordings"
```

This copies new recordings off the card (matched by content, so wiping the card is safe),
transcribes them with local faster-whisper (`--model small` by default, `medium` is more
accurate), and writes `REC####.transcript.txt`, `REC####.md` notes, and `index.md`. Leave
out `--archive` to work in place on the card.

Options: `--engine openai` uses the OpenAI Whisper API, `--denoise` turns on light noise
reduction, `--language en` skips language detection, `--no-notes` transcribes only, and
`--force` redoes recordings that already have notes.

Keys come from environment variables only: `ANTHROPIC_API_KEY` (or an `ant auth login`
profile) and `OPENAI_API_KEY` for `--engine openai`. Notes use `claude-opus-5-5`, with the
API's server-side refusal fallback turned on.

## Open hardware questions

These are from the brief (section 8). The test sketches answer the first three.

- microSD CS: GPIO21 or GPIO3? `test_sd` tells you. If it's 3, set `SD_CS 3` in
  `config.h`. The GAIN pin is then left alone (fixed 60 dB), and the PCB needs a change.
- ADC sample rate: `test_adc` prints the actual conversion rate. If it is far from 64000,
  recordings will play at the wrong pitch, and `SAMPLE_RATE_HZ` in the header must match
  the measured rate.
- ADC noise: if transcripts are poor, the fallback is an INMP441 I2S mic on the same header.
- Standby battery drain: the MAX9814 (about 3 mA) and the SD card stay powered in deep
  sleep. A 500 mAh cell would last about a week asleep. Fixing this needs a load switch on
  the PCB.
