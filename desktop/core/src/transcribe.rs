//! Speech to text with whisper.cpp. The model stays loaded between
//! recordings; loading large-v3-turbo takes a few seconds.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub struct Options<'a> {
    /// ISO code such as "en", or None to detect.
    pub language: Option<&'a str>,
    /// Names and terms that help Whisper spell jargon correctly.
    pub vocabulary: &'a str,
    pub threads: i32,
    pub use_gpu: bool,
}

pub struct TranscriptSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

pub struct Transcriber {
    loaded: Option<(PathBuf, bool, WhisperContext)>,
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::new()
    }
}

/// True when this build has a GPU backend compiled in.
pub fn gpu_compiled() -> bool {
    cfg!(any(feature = "vulkan", feature = "cuda"))
}

impl Transcriber {
    pub fn new() -> Self {
        Self { loaded: None }
    }

    fn context(&mut self, model: &Path, use_gpu: bool) -> Result<&WhisperContext> {
        let reload = !matches!(&self.loaded, Some((p, g, _)) if p == model && *g == use_gpu);
        if reload {
            self.loaded = None;
            let mut params = WhisperContextParameters::default();
            params.use_gpu(use_gpu && gpu_compiled());
            // Flash attention crashes the Vulkan backend on some GPUs and drivers.
            params.flash_attn(false);
            let path = model.to_str().ok_or_else(|| anyhow!("model path is not valid UTF-8"))?;
            let ctx = WhisperContext::new_with_params(path, params)
                .with_context(|| format!("loading Whisper model {}", model.display()))?;
            self.loaded = Some((model.to_path_buf(), use_gpu, ctx));
        }
        Ok(&self.loaded.as_ref().unwrap().2)
    }

    /// Transcribes 16 kHz mono audio. `progress` gets 0-100.
    pub fn run(
        &mut self,
        model: &Path,
        samples: &[f32],
        opts: &Options,
        progress: impl FnMut(i32) + 'static,
    ) -> Result<(Vec<TranscriptSegment>, Option<String>)> {
        let ctx = self.context(model, opts.use_gpu)?;
        let mut state = ctx.create_state().context("creating Whisper state")?;

        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        params.set_language(Some(opts.language.unwrap_or("auto")));
        params.set_n_threads(opts.threads.max(1));
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        // Carrying context across 30 s windows is what makes Whisper loop on
        // the same sentence in long, quiet recordings.
        params.set_no_context(true);
        params.set_no_speech_thold(0.6);
        if !opts.vocabulary.trim().is_empty() {
            params.set_initial_prompt(opts.vocabulary.trim());
        }
        params.set_progress_callback_safe(progress);

        state.full(params, samples).context("Whisper failed")?;

        let lang = whisper_rs::get_lang_str(state.full_lang_id_from_state()).map(|s| s.to_string());
        let mut out: Vec<TranscriptSegment> = Vec::new();
        for seg in state.as_iter() {
            let text = seg.to_str_lossy().map(|t| t.trim().to_string()).unwrap_or_default();
            if text.is_empty() || is_noise(&text) {
                continue;
            }
            // Drop exact repeats, the usual hallucination on silence.
            if out.last().is_some_and(|p| p.text == text) {
                continue;
            }
            out.push(TranscriptSegment { start_ms: seg.start_timestamp() * 10, end_ms: seg.end_timestamp() * 10, text });
        }
        Ok((out, lang))
    }
}

/// Bracketed sound tags Whisper emits for non-speech, e.g. "[Music]".
fn is_noise(t: &str) -> bool {
    let t = t.trim();
    (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')'))
}

/// Default thread count: leave a couple of cores for the UI.
pub fn default_threads() -> i32 {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (n.saturating_sub(2)).clamp(1, 16) as i32
}
