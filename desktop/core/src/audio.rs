//! Decoding any supported audio file to 16 kHz mono f32, which is what
//! Whisper wants. Recorder WAVs are parsed by hand so a file whose header was
//! never finalised (battery died mid-recording) still reads to the end.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

pub const WHISPER_RATE: u32 = 16_000;

pub struct Decoded {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Decoded {
    pub fn duration_ms(&self) -> i64 {
        if self.rate == 0 {
            return 0;
        }
        self.samples.len() as i64 * 1000 / self.rate as i64
    }
}

/// Reads a file and returns 16 kHz mono samples.
pub fn load_for_whisper(path: &Path) -> Result<Vec<f32>> {
    let d = decode(path)?;
    Ok(resample_to(&d.samples, d.rate, WHISPER_RATE))
}

pub fn decode(path: &Path) -> Result<Decoded> {
    let mut head = [0u8; 12];
    let is_wav = File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .map(|_| &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE")
        .unwrap_or(false);
    if is_wav {
        match decode_wav(&std::fs::read(path)?) {
            Ok(d) => return Ok(d),
            Err(e) => log::warn!("own WAV reader failed ({e}), trying symphonia"),
        }
    }
    decode_symphonia(path)
}

struct WavFormat {
    format: u16, // 1 = PCM, 3 = float, 0xFFFE = extensible
    channels: u16,
    rate: u32,
    bits: u16,
}

/// Quick look at a WAV header for the duration, without reading the audio.
pub fn wav_duration_ms(path: &Path) -> Option<i64> {
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    let file_len = std::fs::metadata(path).ok()?.len() as usize;
    let (fmt, _data_start, data_len) = parse_wav_chunks(&buf, file_len).ok()?;
    let frame = fmt.channels as usize * (fmt.bits as usize / 8);
    if frame == 0 || fmt.rate == 0 {
        return None;
    }
    Some((data_len / frame) as i64 * 1000 / fmt.rate as i64)
}

/// Returns the format, where the data starts and how long it really is.
/// `buf` may be just the first few KB of the file; `file_len` is the real size.
fn parse_wav_chunks(buf: &[u8], file_len: usize) -> Result<(WavFormat, usize, usize)> {
    if buf.len() < 12 || &buf[0..4] != b"RIFF" || &buf[8..12] != b"WAVE" {
        bail!("not a WAV file");
    }
    let mut pos = 12;
    let mut fmt = None;
    while pos + 8 <= buf.len() {
        let id = &buf[pos..pos + 4];
        let size = u32::from_le_bytes(buf[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = pos + 8;
        if id == b"fmt " {
            if body + 16 > buf.len() {
                bail!("truncated fmt chunk");
            }
            let b = &buf[body..];
            let mut format = u16::from_le_bytes([b[0], b[1]]);
            let channels = u16::from_le_bytes([b[2], b[3]]);
            let rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            let bits = u16::from_le_bytes([b[14], b[15]]);
            if format == 0xFFFE && size >= 26 && body + 26 <= buf.len() {
                // WAVE_FORMAT_EXTENSIBLE: the real format is the first two bytes of the GUID.
                format = u16::from_le_bytes([b[24], b[25]]);
            }
            fmt = Some(WavFormat { format, channels, rate, bits });
        } else if id == b"data" {
            let f = fmt.ok_or_else(|| anyhow!("data chunk before fmt chunk"))?;
            let available = file_len.saturating_sub(body);
            // The recorder writes 0 or a stale size until it finalises the
            // header; take the data as running to the end of the file then.
            let len = if size == 0 || size > available { available } else { size };
            return Ok((f, body, len));
        }
        pos = body + size + (size & 1);
    }
    bail!("no data chunk found")
}

fn decode_wav(raw: &[u8]) -> Result<Decoded> {
    let (fmt, start, len) = parse_wav_chunks(raw, raw.len())?;
    let data = &raw[start..start + len];
    let ch = fmt.channels.max(1) as usize;
    let bytes = (fmt.bits / 8) as usize;
    if bytes == 0 {
        bail!("bad bit depth {}", fmt.bits);
    }
    let frames = data.len() / (bytes * ch);
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut acc = 0f32;
        for c in 0..ch {
            let o = (f * ch + c) * bytes;
            let s = &data[o..o + bytes];
            acc += match (fmt.format, fmt.bits) {
                (1, 8) => (s[0] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
                (1, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                (1, 32) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
                (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                (3, 64) => f64::from_le_bytes(s[..8].try_into().unwrap()) as f32,
                (f, b) => bail!("unsupported WAV format {f} with {b} bits"),
            };
        }
        out.push(acc / ch as f32);
    }
    Ok(Decoded { samples: out, rate: fmt.rate })
}

fn decode_symphonia(path: &Path) -> Result<Decoded> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .context("unsupported or damaged audio file")?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("no audio track"))?;
    let track_id = track.id;
    let mut rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;

    let mut out = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(e)) => {
                log::warn!("skipping bad packet: {e}");
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let ch = spec.channels.count().max(1);
        let b = buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if b.capacity() < decoded.capacity() * ch {
            *b = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        b.copy_interleaved_ref(decoded);
        for frame in b.samples().chunks(ch) {
            out.push(frame.iter().sum::<f32>() / ch as f32);
        }
    }
    if rate == 0 {
        bail!("unknown sample rate");
    }
    Ok(Decoded { samples: out, rate })
}

/// Resamples mono audio. A two-pole low pass runs first when going down in
/// rate so speech above the new Nyquist frequency does not alias.
pub fn resample_to(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let filtered;
    let src: &[f32] = if to < from {
        filtered = lowpass(input, from as f32, to as f32 * 0.45);
        &filtered
    } else {
        input
    };
    let ratio = from as f64 / to as f64;
    let n = ((src.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = i as f64 * ratio;
        let i0 = x.floor() as usize;
        let frac = (x - i0 as f64) as f32;
        let a = src[i0.min(src.len() - 1)];
        let b = src[(i0 + 1).min(src.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// Two cascaded RBJ biquad low passes (fourth order overall).
fn lowpass(x: &[f32], rate: f32, cutoff: f32) -> Vec<f32> {
    let w0 = 2.0 * std::f32::consts::PI * cutoff / rate;
    let alpha = w0.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
    let cos = w0.cos();
    let a0 = 1.0 + alpha;
    let b0 = (1.0 - cos) / 2.0 / a0;
    let b1 = (1.0 - cos) / a0;
    let b2 = b0;
    let a1 = -2.0 * cos / a0;
    let a2 = (1.0 - alpha) / a0;
    let mut y = x.to_vec();
    for _ in 0..2 {
        let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
        for v in y.iter_mut() {
            let x0 = *v;
            let out = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = out;
            *v = out;
        }
    }
    y
}

/// Brings speech to about -20 dBFS. The level is measured over the louder
/// half of 30 ms frames so long silences do not inflate the gain. Gain is
/// capped at +30 dB and peaks are soft-limited.
pub fn normalize(samples: &mut [f32], rate: u32) {
    let frame = (rate as usize * 30 / 1000).max(1);
    let mut energies: Vec<f32> = samples
        .chunks(frame)
        .map(|c| c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32)
        .collect();
    if energies.is_empty() {
        return;
    }
    energies.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let top = &energies[..energies.len().div_ceil(2)];
    let rms = (top.iter().sum::<f32>() / top.len() as f32).sqrt();
    if rms < 1e-6 {
        return;
    }
    let target = 10f32.powf(-20.0 / 20.0);
    let gain = (target / rms).min(10f32.powf(30.0 / 20.0));
    for s in samples.iter_mut() {
        let v = *s * gain;
        *s = if v.abs() > 0.9 { v.signum() * (0.9 + 0.1 * ((v.abs() - 0.9) / 0.1).tanh()) } else { v };
    }
}

/// True when the audio is basically silence (every 30 ms frame below -50 dBFS).
pub fn is_silent(samples: &[f32], rate: u32) -> bool {
    let frame = (rate as usize * 30 / 1000).max(1);
    let thresh = 10f32.powf(-50.0 / 20.0);
    !samples.chunks(frame).any(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt() > thresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(samples: &[i16], rate: u32, declared_data: Option<u32>) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * 2).to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&declared_data.unwrap_or(data_len).to_le_bytes());
        for s in samples {
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    #[test]
    fn reads_unfinalised_header() {
        let samples: Vec<i16> = (0..16000).map(|i| ((i as f32 * 0.1).sin() * 8000.0) as i16).collect();
        let d = decode_wav(&wav_bytes(&samples, 16000, Some(0))).unwrap();
        assert_eq!(d.samples.len(), 16000);
        assert_eq!(d.duration_ms(), 1000);
        let d = decode_wav(&wav_bytes(&samples, 16000, Some(u32::MAX))).unwrap();
        assert_eq!(d.samples.len(), 16000);
    }

    #[test]
    fn duration_from_header() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("REC0001.WAV");
        std::fs::write(&p, wav_bytes(&vec![0i16; 32000], 16000, Some(0))).unwrap();
        assert_eq!(wav_duration_ms(&p), Some(2000));
    }

    #[test]
    fn resample_length() {
        let x = vec![0.1f32; 44100];
        let y = resample_to(&x, 44100, 16000);
        assert!((y.len() as i64 - 16000).abs() <= 1);
        // DC passes through the low pass unchanged (after settling).
        assert!((y[8000] - 0.1).abs() < 1e-3);
    }

    #[test]
    fn normalize_quiet_speech() {
        let rate = 16000;
        let mut x: Vec<f32> = (0..rate).map(|i| (i as f32 * 0.05).sin() * 0.01).collect();
        normalize(&mut x, rate);
        let rms = (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        assert!((rms - 0.1).abs() < 0.02, "rms {rms}");
        assert!(!is_silent(&x, rate));
        assert!(is_silent(&vec![0.0; 16000], rate));
    }
}
