// Import WAVs, or the uncompressed ZIP the recorder serves. ZIP entries are
// sliced straight out of the picked file, so nothing large is copied in memory.

import { getRec, putAudio, putRec, type Rec } from "./db";
import { durationOf, readWavInfo } from "./wav";

interface Entry {
  name: string;
  blob: Blob;
}

async function zipEntries(zip: Blob): Promise<Entry[]> {
  const tailLen = Math.min(zip.size, 22 + 65535);
  const tail = new DataView(await zip.slice(zip.size - tailLen).arrayBuffer());
  let eocd = -1;
  for (let i = tail.byteLength - 22; i >= 0; i--) {
    if (tail.getUint32(i, true) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new Error("not a valid ZIP file");
  const count = tail.getUint16(eocd + 10, true);
  const cdSize = tail.getUint32(eocd + 12, true);
  const cdOffset = tail.getUint32(eocd + 16, true);
  const cd = new DataView(await zip.slice(cdOffset, cdOffset + cdSize).arrayBuffer());
  const decoder = new TextDecoder();

  const out: Entry[] = [];
  for (let p = 0, i = 0; i < count; i++) {
    if (cd.getUint32(p, true) !== 0x02014b50) throw new Error("damaged ZIP directory");
    const method = cd.getUint16(p + 10, true);
    const size = cd.getUint32(p + 20, true);
    const nameLen = cd.getUint16(p + 28, true);
    const extraLen = cd.getUint16(p + 30, true);
    const commentLen = cd.getUint16(p + 32, true);
    const local = cd.getUint32(p + 42, true);
    const name = decoder.decode(new Uint8Array(cd.buffer, p + 46, nameLen));
    p += 46 + nameLen + extraLen + commentLen;

    const base = name.split("/").pop() ?? "";
    if (!/\.wav$/i.test(base) || name.startsWith("__MACOSX")) continue;
    if (method !== 0) throw new Error("this ZIP is compressed; import the ZIP saved from the recorder, or the WAV files");

    const lh = new DataView(await zip.slice(local, local + 30).arrayBuffer());
    const start = local + 30 + lh.getUint16(26, true) + lh.getUint16(28, true);
    out.push({ name: base, blob: zip.slice(start, start + size, "audio/wav") });
  }
  return out;
}

/** Content fingerprint: size plus the first and last 256 KB. */
async function fingerprint(blob: Blob): Promise<string> {
  const part = 256 * 1024;
  const head = await blob.slice(0, part).arrayBuffer();
  const tail = await blob.slice(Math.max(part, blob.size - part)).arrayBuffer();
  const sizeBytes = new TextEncoder().encode(String(blob.size));
  const all = new Uint8Array(sizeBytes.length + head.byteLength + tail.byteLength);
  all.set(sizeBytes, 0);
  all.set(new Uint8Array(head), sizeBytes.length);
  all.set(new Uint8Array(tail), sizeBytes.length + head.byteLength);
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", all));
  return [...hash.slice(0, 12)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

export interface ImportResult {
  added: number;
  skipped: number;
  errors: string[];
}

export async function importFiles(files: File[]): Promise<ImportResult> {
  const result: ImportResult = { added: 0, skipped: 0, errors: [] };
  let entries: Entry[] = [];
  for (const f of files) {
    try {
      if (/\.zip$/i.test(f.name) || f.type.includes("zip")) entries = entries.concat(await zipEntries(f));
      else entries.push({ name: f.name, blob: f });
    } catch (e) {
      result.errors.push(`${f.name}: ${(e as Error).message}`);
    }
  }

  // Ask the browser not to evict our data under storage pressure.
  await navigator.storage?.persist?.().catch(() => false);

  const now = Date.now();
  for (const [i, e] of entries.entries()) {
    try {
      const info = await readWavInfo(e.blob);
      const id = await fingerprint(e.blob);
      if (await getRec(id)) {
        result.skipped++;
        continue;
      }
      await putAudio(id, e.blob);
      const rec: Rec = {
        id,
        name: e.name,
        importedAt: now + i, // keeps the order of a batch
        size: e.blob.size,
        duration: durationOf(info),
        status: "new",
      };
      await putRec(rec);
      result.added++;
    } catch (err) {
      result.errors.push(`${e.name}: ${(err as Error).message}`);
    }
  }
  return result;
}
