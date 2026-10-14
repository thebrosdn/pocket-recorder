r"""Turn pocket-recorder WAV files into transcripts and notes.

    python notes.py E:\                       # process the SD card in place
    python notes.py E:\ --archive ~/Recordings  # copy new files off the card first

For each REC####.WAV this writes, next to the audio:
    REC####.transcript.txt   timestamped Whisper transcript
    REC####.md               title, summary, key points, action items
and rebuilds index.md for the folder.

Keys come from the environment only: ANTHROPIC_API_KEY (or an `ant auth login`
profile) for notes, OPENAI_API_KEY when --engine openai is used.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import io
import json
import re
import shutil
import struct
import sys
import wave
from dataclasses import dataclass
from pathlib import Path

import numpy as np

SAMPLE_RATE = 16000
CHUNK_SECONDS = 10 * 60
CHUNK_SEARCH_SECONDS = 30  # look this far back for a quiet place to split
TARGET_RMS_DBFS = -20.0
MAX_GAIN_DB = 30.0
NOTES_MODEL = "claude-opus-5-5"

WAV_RE = re.compile(r"^REC\d{4}\.wav$", re.IGNORECASE)


@dataclass
class Segment:
    start: float
    end: float
    text: str


# ---------------------------------------------------------------- audio


def load_wav(path: Path) -> np.ndarray:
    """Reads a 16-bit PCM WAV as float32 mono at 16 kHz.

    Tolerates a stale header (power loss mid-recording): the data chunk is
    taken to run to the end of the file when its declared size is missing,
    zero, or larger than the file.
    """
    raw = path.read_bytes()
    if raw[:4] != b"RIFF" or raw[8:12] != b"WAVE":
        raise ValueError(f"{path.name}: not a WAV file")

    fmt = None
    pos = 12
    while pos + 8 <= len(raw):
        cid, size = raw[pos : pos + 4], struct.unpack("<I", raw[pos + 4 : pos + 8])[0]
        body = pos + 8
        if cid == b"fmt ":
            fmt = struct.unpack("<HHIIHH", raw[body : body + 16])
        elif cid == b"data":
            end = len(raw) if size == 0 or body + size > len(raw) else body + size
            pcm = raw[body:end]
            break
        pos = body + size + (size & 1)
    else:
        raise ValueError(f"{path.name}: no data chunk")

    if fmt is None:
        raise ValueError(f"{path.name}: no fmt chunk")
    audio_format, channels, rate, _, _, bits = fmt
    if audio_format != 1 or bits != 16:
        raise ValueError(f"{path.name}: expected 16-bit PCM, got format {audio_format}/{bits} bit")

    pcm = pcm[: len(pcm) // (2 * channels) * 2 * channels]
    x = np.frombuffer(pcm, dtype="<i2").astype(np.float32) / 32768.0
    if channels > 1:
        x = x.reshape(-1, channels).mean(axis=1)
    if rate != SAMPLE_RATE:
        n = int(len(x) * SAMPLE_RATE / rate)
        x = np.interp(np.linspace(0, len(x) - 1, n), np.arange(len(x)), x).astype(np.float32)
    return x


def preprocess(x: np.ndarray, denoise: bool) -> np.ndarray:
    if not len(x):
        return x
    x = x - x.mean()
    if denoise:
        import noisereduce  # optional dependency

        x = noisereduce.reduce_noise(y=x, sr=SAMPLE_RATE, stationary=True, prop_decrease=0.6)
        x = x.astype(np.float32)

    # Normalise loudness: aim for a target RMS, but don't let the loud parts
    # (ignoring isolated clicks) clip, and don't amplify silence without limit.
    rms = float(np.sqrt(np.mean(x**2))) or 1e-9
    near_peak = float(np.percentile(np.abs(x), 99.9)) or 1e-9
    gain = min(10 ** (TARGET_RMS_DBFS / 20) / rms, 0.95 / near_peak, 10 ** (MAX_GAIN_DB / 20))
    return np.clip(x * gain, -1.0, 1.0).astype(np.float32)


def split_chunks(x: np.ndarray) -> list[tuple[float, np.ndarray]]:
    """Splits into ~10 minute chunks, cutting at the quietest 50 ms nearby."""
    size, search, frame = CHUNK_SECONDS * SAMPLE_RATE, CHUNK_SEARCH_SECONDS * SAMPLE_RATE, SAMPLE_RATE // 20
    chunks, start = [], 0
    while len(x) - start > size:
        lo = start + size - search
        window = x[lo : start + size]
        energy = (window[: len(window) // frame * frame].reshape(-1, frame) ** 2).mean(axis=1)
        cut = lo + int(np.argmin(energy)) * frame + frame // 2
        chunks.append((start / SAMPLE_RATE, x[start:cut]))
        start = cut
    chunks.append((start / SAMPLE_RATE, x[start:]))
    return chunks


def to_wav_bytes(x: np.ndarray) -> bytes:
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SAMPLE_RATE)
        w.writeframes((x * 32767).astype("<i2").tobytes())
    return buf.getvalue()


# ---------------------------------------------------------------- transcription


class LocalWhisper:
    def __init__(self, model: str, language: str | None):
        from faster_whisper import WhisperModel

        print(f"loading faster-whisper '{model}' ...")
        self.model = WhisperModel(model, device="auto", compute_type="auto")
        self.language = language

    def transcribe(self, x: np.ndarray) -> list[Segment]:
        segments, _ = self.model.transcribe(x, language=self.language, vad_filter=True, beam_size=5)
        return [Segment(s.start, s.end, s.text.strip()) for s in segments]


class OpenAIWhisper:
    def __init__(self, language: str | None):
        from openai import OpenAI

        self.client = OpenAI()
        self.language = language

    def transcribe(self, x: np.ndarray) -> list[Segment]:
        kwargs = {"language": self.language} if self.language else {}
        resp = self.client.audio.transcriptions.create(
            model="whisper-1",
            file=("chunk.wav", to_wav_bytes(x), "audio/wav"),
            response_format="verbose_json",
            **kwargs,
        )
        return [Segment(s.start, s.end, s.text.strip()) for s in resp.segments or []]


def transcribe(engine, x: np.ndarray) -> list[Segment]:
    out = []
    chunks = split_chunks(x)
    for i, (offset, chunk) in enumerate(chunks, 1):
        if len(chunks) > 1:
            print(f"  chunk {i}/{len(chunks)}")
        for s in engine.transcribe(chunk):
            if s.text:
                out.append(Segment(s.start + offset, s.end + offset, s.text))
    return out


def stamp(seconds: float) -> str:
    s = int(seconds)
    return f"{s // 3600:02d}:{s // 60 % 60:02d}:{s % 60:02d}"


# ---------------------------------------------------------------- notes

SYSTEM_PROMPT = """You write notes from recordings made on a pocket voice recorder: \
lectures and classes heard from a few metres away, meetings, and close conversations.

The transcript was produced by Whisper from a small microphone, so expect \
mis-heard words, missing punctuation and occasional nonsense during noise. Read \
through those errors to what was meant, but never add facts that are not in the \
recording. Write the notes in the language the transcript is in.

- title: short and specific, under 10 words
- summary: 3 to 5 lines of plain prose
- key_points: the ideas, facts, decisions and numbers worth keeping
- action_items: tasks, deadlines, homework or follow-ups that were mentioned, with \
who and when if stated. Empty list if there are none."""


def make_notes(client, transcript: str):
    from pydantic import BaseModel

    class Notes(BaseModel):
        title: str
        summary: str
        key_points: list[str]
        action_items: list[str]

    response = client.beta.messages.parse(
        model=NOTES_MODEL,
        max_tokens=16000,
        system=SYSTEM_PROMPT,
        messages=[{"role": "user", "content": f"<transcript>\n{transcript}\n</transcript>"}],
        output_config={"effort": "medium"},
        output_format=Notes,
        # If the model declines (rare for this content), the API retries on a
        # fallback model inside the same call.
        betas=["server-side-fallback-2026-07-01"],
        extra_body={"fallbacks": "default"},
    )
    if response.stop_reason == "refusal" or response.parsed_output is None:
        raise RuntimeError(f"no notes returned (stop_reason={response.stop_reason})")
    return response.parsed_output


def write_notes_md(path: Path, wav: Path, date: str, duration: float, notes) -> None:
    lines = [
        "---",
        f"title: {json.dumps(notes.title, ensure_ascii=False)}",
        f"date: {date}",
        f"duration: {stamp(duration)}",
        f"audio: {wav.name}",
        "---",
        "",
        f"# {notes.title}",
        "",
        f"{date} · {stamp(duration)} · [{wav.name}]({wav.name}) · [transcript]({wav.stem}.transcript.txt)",
        "",
        "## Summary",
        "",
        notes.summary.strip(),
        "",
        "## Key points",
        "",
        *[f"- {p}" for p in notes.key_points],
        "",
        "## Action items",
        "",
        *([f"- [ ] {a}" for a in notes.action_items] or ["None."]),
        "",
    ]
    path.write_text("\n".join(lines), encoding="utf-8")


# ---------------------------------------------------------------- folder handling


def read_front_matter(md: Path) -> dict:
    text = md.read_text(encoding="utf-8")
    if not text.startswith("---"):
        return {}
    meta = {}
    for line in text.split("---", 2)[1].strip().splitlines():
        key, _, value = line.partition(":")
        value = value.strip()
        meta[key.strip()] = json.loads(value) if value.startswith('"') else value
    return meta


def write_index(folder: Path) -> None:
    rows = []
    for md in sorted(folder.glob("*.md")):
        if md.name.lower() == "index.md":
            continue
        meta = read_front_matter(md)
        if meta:
            rows.append(meta | {"file": md.name})
    rows.sort(key=lambda r: (r.get("date", ""), r["file"]))
    lines = ["# Recordings", "", "| Date | Title | Length | Audio |", "|---|---|---|---|"]
    for r in rows:
        title = r.get("title", "").replace("|", "\\|")
        lines.append(f"| {r.get('date', '')} | [{title}]({r['file']}) | {r.get('duration', '')} | {r.get('audio', '')} |")
    (folder / "index.md").write_text("\n".join(lines) + "\n", encoding="utf-8")


def recording_date(wav: Path) -> str:
    """Date for the notes. The recorder has no clock, so FAT timestamps are
    meaningless; archived files carry their import date in the name instead."""
    m = re.match(r"(\d{4}-\d{2}-\d{2})_", wav.name)
    if m:
        return m.group(1)
    mtime = dt.datetime.fromtimestamp(wav.stat().st_mtime)
    return (mtime if mtime.year >= 2024 else dt.datetime.now()).date().isoformat()


def import_from_card(card: Path, archive: Path) -> None:
    """Copies new REC####.WAV files into the archive as YYYY-MM-DD_REC####.wav.
    Files are matched by content hash, so a card that is wiped and restarts at
    REC0001 never overwrites or re-imports anything."""
    archive.mkdir(parents=True, exist_ok=True)
    seen_file = archive / ".imported.json"
    seen = json.loads(seen_file.read_text()) if seen_file.exists() else {}
    today = dt.date.today().isoformat()

    for wav in sorted(p for p in card.iterdir() if WAV_RE.match(p.name)):
        digest = hashlib.sha1(wav.read_bytes()).hexdigest()
        if digest in seen:
            continue
        dest = archive / f"{today}_{wav.stem}.wav"
        n = 2
        while dest.exists():
            dest = archive / f"{today}_{wav.stem}_{n}.wav"
            n += 1
        shutil.copy2(wav, dest)
        seen[digest] = dest.name
        print(f"imported {wav.name} -> {dest.name}")
    seen_file.write_text(json.dumps(seen, indent=1))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("folder", type=Path, help="SD card root or a folder of recordings")
    ap.add_argument("--archive", type=Path, help="copy new recordings here first, and work there")
    ap.add_argument("--engine", choices=["local", "openai"], default="local")
    ap.add_argument("--model", default="small", help="faster-whisper model (small, medium, large-v3 ...)")
    ap.add_argument("--language", help="force a language code, e.g. en (default: auto detect)")
    ap.add_argument("--denoise", action="store_true", help="light stationary noise reduction")
    ap.add_argument("--no-notes", action="store_true", help="transcribe only, skip the Claude notes")
    ap.add_argument("--force", action="store_true", help="redo recordings that already have notes")
    args = ap.parse_args()

    folder = args.folder
    if args.archive:
        import_from_card(folder, args.archive)
        folder = args.archive
    wavs = sorted(p for p in folder.iterdir() if p.suffix.lower() == ".wav")

    todo = [w for w in wavs if args.force or not (w.with_suffix(".md")).exists()]
    if not todo:
        print("nothing new to process")
        write_index(folder)
        return 0

    engine = OpenAIWhisper(args.language) if args.engine == "openai" else LocalWhisper(args.model, args.language)
    client = None
    if not args.no_notes:
        import anthropic

        client = anthropic.Anthropic()

    failures = 0
    for wav in todo:
        print(f"{wav.name}")
        try:
            x = load_wav(wav)
            duration = len(x) / SAMPLE_RATE
            if duration < 1.0:
                print("  shorter than 1 s, skipped")
                continue
            segments = transcribe(engine, preprocess(x, args.denoise))
            transcript = "\n".join(f"[{stamp(s.start)}] {s.text}" for s in segments)
            wav.with_name(f"{wav.stem}.transcript.txt").write_text(transcript + "\n", encoding="utf-8")
            print(f"  {stamp(duration)}, {len(segments)} segments")

            if client is None:
                continue
            if not transcript.strip():
                notes = type("Empty", (), {"title": "No speech detected", "summary": "Whisper found no speech in this recording.",
                                           "key_points": [], "action_items": []})()
            else:
                notes = make_notes(client, transcript)
            write_notes_md(wav.with_suffix(".md"), wav, recording_date(wav), duration, notes)
            print(f"  notes: {notes.title}")
        except Exception as e:  # keep going with the other recordings
            failures += 1
            print(f"  FAILED: {e}", file=sys.stderr)

    write_index(folder)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
