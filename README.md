# Pocket recorder

Pocket voice recorder and note taker on a Seeed XIAO ESP32S3 Sense with a MAX9814 mic.
Press REC and it records 16 kHz mono WAV to microSD. On a computer, a Python script
transcribes the recordings with Whisper and has Claude write notes.

The full hardware brief is in [docs/BRIEF.md](docs/BRIEF.md).

```
firmware/    PlatformIO project (Arduino core 3.x)
  include/config.h     every pin, gain, filter, timeout and LED constant
  src/app/             the recorder firmware
  src/hwtest/          bring-up sketches for the first three steps
companion/   notes.py: WAV -> transcript -> notes
docs/        project brief
```

## Firmware

Install PlatformIO (`pip install platformio`), then from `firmware/`:

| Step | Command | What to check |
|---|---|---|
| 1. LED + buttons | `pio run -e test_blink -t upload` | LED blinks; held button keeps it lit; presses print on serial |
| 2. microSD | `pio run -e test_sd -t upload` | Prints which CS pin works (21 or 3) and write speed |
| 3. Mic | `pio run -e test_adc -t upload` | Average sits steady; peak-to-peak swings when you talk |
| 4+. Recorder | `pio run -e recorder -t upload` | Record, pull the card, listen |

Watch serial output with `pio device monitor`. If a board won't take an upload, hold BOOT
while plugging in USB.

### Using it

| Action | Result |
|---|---|
| REC press | start / stop recording (LED solid while recording) |
| PWR short press | card check: two quick blinks = OK; retries a missing card |
| PWR hold 1.5 s | stop recording if needed, one blink, deep sleep |
| PWR press while asleep | wake (long blink at boot) |
| 5 min idle | deep sleep |

| LED | Meaning |
|---|---|
| one long blink | booting |
| short blink every 3 s | idle, ready |
| solid | recording |
| three fast blinks, repeating | SD card missing or failed |

Files are `REC0001.WAV`, `REC0002.WAV`, ... in the card root. The header is rewritten every
5 s, so a dead battery loses at most the last few seconds. The companion script also reads
files whose header was never finalised.

### How recording works

The continuous ADC driver samples GPIO5 at 64 kHz. A sampler task averages each 4 samples
down to 16 kHz, removes the DC bias with a 30 Hz high pass, applies the optional digital
gain, and soft-limits peaks above 24000 so loud close speech never hard-clips. Samples go
through a 256 KB stream buffer in PSRAM (about 8 s of audio) to a writer task that writes
16 KB blocks to the card. A slow SD write can't stall sampling; if the buffer ever
overflows, the dropped samples are counted and printed when recording stops.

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
