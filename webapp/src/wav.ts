// WAV parsing and chunking. Audio is read from the stored Blob ten minutes at
// a time, so an hour-long recording never sits in memory all at once.

export interface WavInfo {
  dataOffset: number;
  dataBytes: number;
  sampleRate: number;
  channels: number;
}

const CHUNK_SECONDS = 10 * 60; // also keeps each upload under Whisper's 25 MB limit
const SEARCH_SECONDS = 30; // look this far back for a quiet place to cut
const TARGET_RMS = 10 ** (-20 / 20);
const MAX_GAIN = 10 ** (30 / 20);

/** Tolerates a header that was never finalised (power loss mid-recording). */
export async function readWavInfo(blob: Blob): Promise<WavInfo> {
  const v = new DataView(await blob.slice(0, 65536).arrayBuffer());
  const tag = (o: number) => String.fromCharCode(v.getUint8(o), v.getUint8(o + 1), v.getUint8(o + 2), v.getUint8(o + 3));
  if (v.byteLength < 12 || tag(0) !== "RIFF" || tag(8) !== "WAVE") throw new Error("not a WAV file");

  let fmt: { format: number; channels: number; rate: number; bits: number } | null = null;
  for (let pos = 12; pos + 8 <= v.byteLength; ) {
    const id = tag(pos);
    const size = v.getUint32(pos + 4, true);
    const body = pos + 8;
    if (id === "fmt ") {
      fmt = {
        format: v.getUint16(body, true),
        channels: v.getUint16(body + 2, true),
        rate: v.getUint32(body + 4, true),
        bits: v.getUint16(body + 14, true),
      };
    } else if (id === "data") {
      if (!fmt) throw new Error("WAV has no format chunk");
      if (fmt.format !== 1 || fmt.bits !== 16) throw new Error("only 16-bit PCM WAV is supported");
      let bytes = size === 0 || body + size > blob.size ? blob.size - body : size;
      bytes -= bytes % (2 * fmt.channels);
      return { dataOffset: body, dataBytes: bytes, sampleRate: fmt.rate, channels: fmt.channels };
    }
    pos = body + size + (size & 1);
  }
  throw new Error("WAV has no audio data");
}

export const durationOf = (w: WavInfo) => w.dataBytes / (2 * w.channels) / w.sampleRate;

function toMono(buf: ArrayBuffer, channels: number): Float32Array {
  const pcm = new Int16Array(buf, 0, buf.byteLength >> 1);
  const n = Math.floor(pcm.length / channels);
  const out = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    let s = 0;
    for (let c = 0; c < channels; c++) s += pcm[i * channels + c];
    out[i] = s / channels / 32768;
  }
  return out;
}

/** Remove DC, then bring speech to a steady level without clipping. */
function normalise(x: Float32Array): Float32Array {
  if (!x.length) return x;
  let mean = 0;
  for (const s of x) mean += s;
  mean /= x.length;
  let sq = 0;
  for (let i = 0; i < x.length; i++) {
    x[i] -= mean;
    sq += x[i] * x[i];
  }
  const rms = Math.sqrt(sq / x.length) || 1e-9;
  // 99.9th percentile of |x| from a subsample: ignores isolated clicks.
  const step = Math.max(1, Math.floor(x.length / 200000));
  const mags: number[] = [];
  for (let i = 0; i < x.length; i += step) mags.push(Math.abs(x[i]));
  mags.sort((a, b) => a - b);
  const nearPeak = mags[Math.floor(mags.length * 0.999)] || 1e-9;

  const gain = Math.min(TARGET_RMS / rms, 0.95 / nearPeak, MAX_GAIN);
  for (let i = 0; i < x.length; i++) x[i] = Math.max(-1, Math.min(1, x[i] * gain));
  return x;
}

function quietestCut(x: Float32Array, from: number, rate: number): number {
  const frame = Math.floor(rate / 20);
  let best = x.length;
  let bestEnergy = Infinity;
  for (let f = from; f + frame <= x.length; f += frame) {
    let e = 0;
    for (let i = f; i < f + frame; i++) e += x[i] * x[i];
    if (e < bestEnergy) {
      bestEnergy = e;
      best = f + (frame >> 1);
    }
  }
  return best;
}

export function encodeWav(x: Float32Array, rate: number): Blob {
  const buf = new ArrayBuffer(44 + x.length * 2);
  const v = new DataView(buf);
  const str = (o: number, s: string) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  str(0, "RIFF");
  v.setUint32(4, 36 + x.length * 2, true);
  str(8, "WAVEfmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  str(36, "data");
  v.setUint32(40, x.length * 2, true);
  const pcm = new Int16Array(buf, 44);
  for (let i = 0; i < x.length; i++) pcm[i] = Math.round(x[i] * 32767);
  return new Blob([buf], { type: "audio/wav" });
}

/** Yields normalised mono WAV chunks of about ten minutes, cut at quiet points. */
export async function* audioChunks(blob: Blob, w: WavInfo): AsyncGenerator<{ offset: number; wav: Blob; index: number; count: number }> {
  const frameBytes = 2 * w.channels;
  const total = w.dataBytes / frameBytes;
  const size = CHUNK_SECONDS * w.sampleRate;
  const count = Math.max(1, Math.ceil(total / size));
  let start = 0;
  let index = 0;
  while (start < total) {
    const end = Math.min(total, start + size);
    const buf = await blob.slice(w.dataOffset + start * frameBytes, w.dataOffset + end * frameBytes).arrayBuffer();
    const mono = toMono(buf, w.channels);
    const cut = end < total ? quietestCut(mono, mono.length - SEARCH_SECONDS * w.sampleRate, w.sampleRate) : mono.length;
    yield { offset: start / w.sampleRate, wav: encodeWav(normalise(mono.subarray(0, cut)), w.sampleRate), index: index++, count };
    start += cut;
  }
}
