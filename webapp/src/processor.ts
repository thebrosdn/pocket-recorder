// Runs recordings through Whisper and then Claude, one at a time.

import { getAudio, getRec, listRecs, updateRec, type Notes } from "./db";
import { writeNotes } from "./notes";
import { hasKeys, loadSettings } from "./settings";
import { transcribe, transcriptText } from "./transcribe";

const queue: string[] = [];
const listeners = new Set<() => void>();
let running = false;
let wakeLock: { release(): Promise<void> } | null = null;

export const onChange = (fn: () => void) => listeners.add(fn);
const notify = () => listeners.forEach((fn) => fn());

export const isQueued = (id: string) => queue.includes(id);

export function enqueue(ids: string[]): void {
  for (const id of ids) if (!queue.includes(id)) queue.push(id);
  notify();
  void run();
}

/** Work interrupted by closing the app is marked for a retry. */
export async function recoverInterrupted(): Promise<void> {
  for (const r of await listRecs()) {
    if (r.status === "working") await updateRec(r.id, { status: "error", error: "Interrupted. Tap Retry.", progress: undefined });
  }
}

async function run(): Promise<void> {
  if (running) return;
  running = true;
  // iOS suspends background tabs; keeping the screen on keeps the work going.
  try {
    wakeLock = await (navigator as any).wakeLock?.request("screen");
  } catch {
    wakeLock = null;
  }
  while (queue.length) {
    await processOne(queue[0]);
    queue.shift();
    notify();
  }
  await wakeLock?.release().catch(() => {});
  wakeLock = null;
  running = false;
}

async function processOne(id: string): Promise<void> {
  const settings = loadSettings();
  const progress = async (msg: string) => {
    await updateRec(id, { status: "working", progress: msg, error: undefined });
    notify();
  };
  try {
    if (!hasKeys(settings)) throw new Error("Add your OpenAI and Anthropic API keys in Settings first.");
    const rec = await getRec(id);
    const audio = await getAudio(id);
    if (!rec || !audio) throw new Error("Recording not found.");

    let segments = rec.segments;
    if (!segments) {
      await progress("Transcribing…");
      segments = await transcribe(audio, settings.openaiKey, settings.language, (m) => void progress(m));
      await updateRec(id, { segments });
    }

    let notes: Notes;
    if (!segments.length) {
      notes = { title: "No speech detected", summary: "Whisper found no speech in this recording.", key_points: [], action_items: [] };
    } else {
      await progress("Writing notes…");
      notes = await writeNotes(transcriptText(segments), settings.anthropicKey);
    }
    await updateRec(id, {
      status: "done",
      notes,
      checked: notes.action_items.map(() => false),
      progress: undefined,
      error: undefined,
    });
  } catch (e) {
    await updateRec(id, { status: "error", error: (e as Error).message, progress: undefined });
  }
  notify();
}
