# Pocket recorder

Pocket voice recorder and note taker on a Seeed XIAO ESP32S3 Sense with a MAX9814 mic.
Press REC and it records 16 kHz mono WAV to microSD. Press PWR and it opens its own Wi-Fi.
Your phone saves the recordings from there, and the PocketRec web app transcribes them with
Whisper and has Claude write notes. A Python script does the same job on a computer.

The full hardware brief is in [docs/BRIEF.md](docs/BRIEF.md).

```
firmware/    PlatformIO project (Arduino core 3.x)
  include/config.h     every pin, gain, filter, timeout and LED constant
  src/app/             the recorder firmware
  src/hwtest/          bring-up sketches for the first three steps
webapp/      phone app (Vite + TypeScript, installable to the Home Screen)
companion/   notes.py: WAV -> transcript -> notes on a computer
desktop/     Windows notes app (Tauri): recordings -> notes, todos, practice questions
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
| PWR short press | Wi-Fi sync on / off (see below) |
| REC press in Wi-Fi sync | Wi-Fi off, start recording |
| PWR hold 1.5 s | stop recording if needed, one blink, deep sleep |
| PWR press while asleep | wake (long blink at boot) |
| 5 min idle | deep sleep (Wi-Fi sync turns itself off after 10 min unused) |

| LED | Meaning |
|---|---|
| one long blink | booting |
| short blink every 3 s | idle, ready |
| solid | recording |
| two short blinks every 2 s | Wi-Fi sync on |
| three fast blinks, repeating | SD card missing or failed |

### Getting recordings onto your phone

1. Press **PWR** once. The LED starts double-blinking.
2. On the phone, join the Wi-Fi **PocketRec-XXXX** (password `WIFI_AP_PASSWORD` in
   `config.h`, `pocketrec` until you change it).
3. The recorder's page pops up by itself. iOS can't save files from that pop-up, so tap
   **Done**, open **Safari**, and go to **192.168.4.1**.
4. Tap **Save as ZIP**. It lands in Files → Downloads.
5. Rejoin your normal Wi-Fi, open the PocketRec app, tap **Import** and pick the ZIP.
6. Once it's imported, you can delete the files from the recorder on the same page.

The ZIP is uncompressed and streamed straight off the card (about 1 MB/s or more), so an
hour of audio (about 115 MB) takes a minute or two.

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

- Import takes the recorder's ZIP or loose WAV files and skips anything already imported.
- Each recording is sent to Whisper in ~10 minute parts (split at quiet points and
  volume-normalised), then the transcript goes to Claude (`claude-opus-5-5`) for a title,
  summary, key points and action items.
- Keep the app open while it works. It keeps the screen awake so iOS doesn't pause it.
- Notes can be copied as Markdown or shared. Tap a transcript timestamp to play from there.

## Desktop app

`desktop/` is the PC app: import from the card or the recorder's Wi-Fi, local Whisper
transcription, and notes, todos, practice questions and flashcards in a Notion-style
workspace. See [desktop/README.md](desktop/README.md).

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
