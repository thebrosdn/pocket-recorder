// Speech to text with the OpenAI Whisper API, one ~10 minute chunk at a time.

import type { Segment } from "./db";
import { audioChunks, readWavInfo } from "./wav";

async function transcribeChunk(wav: Blob, key: string, language: string): Promise<Segment[]> {
  const form = new FormData();
  form.append("file", wav, "chunk.wav");
  form.append("model", "whisper-1");
  form.append("response_format", "verbose_json");
  if (language) form.append("language", language);

  let res: Response;
  try {
    res = await fetch("https://api.openai.com/v1/audio/transcriptions", {
      method: "POST",
      headers: { Authorization: `Bearer ${key}` },
      body: form,
    });
  } catch {
    // OpenAI's "invalid key" reply has no CORS header, so the browser reports
    // it as a network failure rather than a 401.
    throw new Error("Couldn't reach OpenAI. Check you're online and that your OpenAI API key in Settings is correct.");
  }
  if (!res.ok) {
    let detail = "";
    try {
      detail = (await res.json()).error?.message ?? "";
    } catch {
      /* not JSON */
    }
    if (res.status === 401) throw new Error("OpenAI rejected the API key. Check it in Settings.");
    throw new Error(`Whisper request failed (${res.status}) ${detail}`.trim());
  }
  const data = (await res.json()) as { segments?: { start: number; end: number; text: string }[] };
  return (data.segments ?? []).map((s) => ({ start: s.start, end: s.end, text: s.text.trim() }));
}

export async function transcribe(
  audio: Blob,
  key: string,
  language: string,
  onProgress: (msg: string) => void,
): Promise<Segment[]> {
  const info = await readWavInfo(audio);
  const out: Segment[] = [];
  for await (const chunk of audioChunks(audio, info)) {
    onProgress(chunk.count > 1 ? `Transcribing part ${chunk.index + 1} of ${chunk.count}…` : "Transcribing…");
    for (const s of await transcribeChunk(chunk.wav, key, language)) {
      if (s.text) out.push({ start: s.start + chunk.offset, end: s.end + chunk.offset, text: s.text });
    }
  }
  return out;
}

export function stamp(seconds: number): string {
  const s = Math.floor(seconds);
  const hh = String(Math.floor(s / 3600)).padStart(2, "0");
  const mm = String(Math.floor(s / 60) % 60).padStart(2, "0");
  const ss = String(s % 60).padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}

export const transcriptText = (segs: Segment[]) => segs.map((s) => `[${stamp(s.start)}] ${s.text}`).join("\n");
