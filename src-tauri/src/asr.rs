use flate2::read::GzDecoder;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tinyasr::{Event, Models, Options, Session, Word};

/// Stream-decompress a `.gz` model file to `out_path` if it doesn't already exist
/// or if the source `.gz` size changed since the last extraction.
/// Uses buffered streaming I/O and atomic rename so partial files never corrupt disk state.
pub fn ensure_uncompressed_model(gz_path: &Path, out_path: &Path) -> Result<PathBuf, String> {
    if !gz_path.exists() {
        return Err(format!("Missing compressed model at {}", gz_path.display()));
    }
    let gz_len = gz_path
        .metadata()
        .map_err(|e| format!("Failed to stat {}: {e}", gz_path.display()))?
        .len();
    let marker_path = out_path.with_extension("gzlen");
    let marker_matches = std::fs::read_to_string(&marker_path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .is_some_and(|saved| saved == gz_len);

    if out_path.exists()
        && out_path.metadata().map(|m| m.len() > 0).unwrap_or(false)
        && marker_matches
    {
        return Ok(out_path.to_path_buf());
    }
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create model directory: {e}"))?;
    }

    let tmp_path = out_path.with_extension("tmp");
    let infile =
        File::open(gz_path).map_err(|e| format!("Failed to open {}: {e}", gz_path.display()))?;
    let mut decoder = GzDecoder::new(BufReader::new(infile));
    let outfile = File::create(&tmp_path)
        .map_err(|e| format!("Failed to create {}: {e}", tmp_path.display()))?;
    let mut writer = BufWriter::new(outfile);

    if let Err(e) = std::io::copy(&mut decoder, &mut writer) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to decompress {}: {e}", gz_path.display()));
    }
    drop(writer);

    std::fs::rename(&tmp_path, out_path)
        .map_err(|e| format!("Failed to finalize model {}: {e}", out_path.display()))?;
    let _ = std::fs::write(&marker_path, gz_len.to_string());
    Ok(out_path.to_path_buf())
}

/// Format a slice of TinyASR `Word`s into readable text, respecting `word.join`.
pub fn format_words(words: &[Word]) -> String {
    let mut out = String::new();
    for w in words {
        let t = w.text.trim();
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() && !w.join {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

/// Tracks committed and partial words across a single TinyASR `Session`.
#[derive(Default)]
pub struct SessionTranscript {
    committed: Vec<Word>,
    open: Vec<Word>,
    tail: Vec<Word>,
}

impl SessionTranscript {
    pub fn apply(&mut self, events: Vec<Event>) {
        for ev in events {
            match ev {
                Event::Commit(words) => {
                    self.committed.extend(words);
                    self.open.clear();
                    self.tail.clear();
                }
                Event::Replace(words) => {
                    self.committed = words;
                    self.open.clear();
                    self.tail.clear();
                }
                Event::Partial { open, tail } => {
                    self.open = open;
                    self.tail = tail;
                }
                Event::Eou { .. } => {}
            }
        }
    }

    pub fn current_text(&self) -> String {
        let mut all = Vec::with_capacity(self.committed.len() + self.open.len() + self.tail.len());
        all.extend(self.committed.iter().cloned());
        all.extend(self.open.iter().cloned());
        all.extend(self.tail.iter().cloned());
        format_words(&all)
    }

    pub fn final_text(&self) -> String {
        format_words(&self.committed)
    }
}

pub struct AsrEngine {
    models: Arc<Models>,
}

/// Compute clamped 1..=100 finalization progress percentage without backward jumps.
pub fn compute_finalize_progress(processed: usize, total: usize, finalizing: bool) -> u8 {
    if finalizing {
        return 92;
    }
    if total == 0 {
        return 85;
    }
    let ratio = (processed.min(total) as f64) / (total as f64);
    let pct = (10.0 + ratio * 75.0).round() as i32;
    pct.clamp(1, 85) as u8
}

impl AsrEngine {
    /// Load TinyASR and Silero VAD models from disk using tensor streaming (low peak RAM).
    pub fn load_from_paths(asr_path: &Path, vad_path: &Path) -> Result<Self, String> {
        let mut models = Models::load_file(asr_path, vad_path)
            .map_err(|e| format!("Failed to load TinyASR models: {e}"))?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 4))
            .unwrap_or(2);
        models.set_threads(threads);
        Ok(Self {
            models: Arc::new(models),
        })
    }

    pub fn models(&self) -> Arc<Models> {
        Arc::clone(&self.models)
    }

    pub fn supported_langs(&self) -> Vec<String> {
        self.models
            .langs()
            .into_iter()
            .map(|s| s.to_string())
            .collect()
    }

    pub fn new_session(&self, lang: &str) -> Result<Session<'_>, String> {
        let origin = std::time::Instant::now();
        let opt = Options {
            clock: Some(Box::new(move || origin.elapsed().as_secs_f64())),
            beam: tinyasr::DEFAULT_BEAM,
            ..Options::default()
        };
        Session::new(&self.models, lang, opt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    fn w(text: &str, join: bool) -> Word {
        Word {
            text: text.to_string(),
            start: 0.0,
            end: 0.1,
            join,
        }
    }

    #[test]
    fn positive_format_words_respects_join() {
        let words = vec![w("Hello", false), w(",", true), w("world!", false)];
        assert_eq!(format_words(&words), "Hello, world!");
    }

    #[test]
    fn positive_session_transcript_handles_partial_commit_replace() {
        let mut tr = SessionTranscript::default();
        tr.apply(vec![Event::Partial {
            open: vec![w("Hel", false)],
            tail: vec![w("lo", true)],
        }]);
        assert_eq!(tr.current_text(), "Hello");
        assert_eq!(tr.final_text(), "");

        tr.apply(vec![Event::Commit(vec![w("Hello,", false)])]);
        assert_eq!(tr.final_text(), "Hello,");

        tr.apply(vec![Event::Replace(vec![w("Hello, world.", false)])]);
        assert_eq!(tr.final_text(), "Hello, world.");
    }

    #[test]
    fn negative_decompress_missing_and_corrupt_files() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("missing.gz");
        let out = dir.path().join("out.tzf");
        assert!(ensure_uncompressed_model(&missing, &out).is_err());

        let corrupt = dir.path().join("corrupt.gz");
        let mut f = File::create(&corrupt).unwrap();
        f.write_all(b"not valid gzip bytes").unwrap();
        assert!(ensure_uncompressed_model(&corrupt, &out).is_err());
        assert!(!out.exists());
    }

    #[test]
    fn negative_load_missing_model_returns_err() {
        let dir = TempDir::new().unwrap();
        let res = AsrEngine::load_from_paths(
            &dir.path().join("nope.tzf"),
            &dir.path().join("nope.onnx"),
        );
        assert!(res.is_err());
    }

    #[test]
    fn integration_bundled_models_load_and_silence_returns_empty() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let gz_asr = manifest_dir.join("resources/models/en-ru-uk.tzf.gz");
        let gz_vad = manifest_dir.join("resources/models/silero_vad.onnx.gz");
        if !gz_asr.exists() || !gz_vad.exists() {
            return;
        }

        let dir = TempDir::new().unwrap();
        let asr = ensure_uncompressed_model(&gz_asr, &dir.path().join("en-ru-uk.tzf")).unwrap();
        let vad = ensure_uncompressed_model(&gz_vad, &dir.path().join("silero_vad.onnx")).unwrap();

        let engine = AsrEngine::load_from_paths(&asr, &vad).unwrap();
        let langs = engine.supported_langs();
        assert!(langs.iter().any(|l| l == "en"));

        // Negative case: unsupported language must return Err
        assert!(engine.new_session("zz-invalid").is_err());

        // Negative case: 1.5s of pure silence produces empty transcription
        let mut session = engine.new_session("en").unwrap();
        let silence = vec![0.0f32; 16_000 * 3 / 2];
        let mut tr = SessionTranscript::default();
        tr.apply(session.push(&silence));
        tr.apply(session.finish());
        assert!(tr.final_text().is_empty());
    }

    #[test]
    fn positive_and_negative_compute_finalize_progress() {
        assert_eq!(compute_finalize_progress(0, 10, false), 10);
        assert_eq!(compute_finalize_progress(5, 10, false), 48);
        assert_eq!(compute_finalize_progress(10, 10, false), 85);
        assert_eq!(compute_finalize_progress(15, 10, false), 85);
        assert_eq!(compute_finalize_progress(0, 0, false), 85);
        assert_eq!(compute_finalize_progress(0, 0, true), 92);
    }

    #[test]
    fn positive_model_cache_reextracts_when_source_gz_changes() {
        use flate2::write::GzEncoder;
        use flate2::Compression;

        let dir = TempDir::new().unwrap();
        let gz = dir.path().join("model.tzf.gz");
        let out = dir.path().join("model.tzf");

        let write_gz = |payload: &[u8]| {
            let f = File::create(&gz).unwrap();
            let mut enc = GzEncoder::new(f, Compression::default());
            enc.write_all(payload).unwrap();
            enc.finish().unwrap();
        };

        write_gz(b"version-1-payload");
        let p1 = ensure_uncompressed_model(&gz, &out).unwrap();
        assert_eq!(std::fs::read(&p1).unwrap(), b"version-1-payload");

        // Updated model with different compressed byte length must invalidate cache
        write_gz(b"version-2-longer-model-payload-data");
        let p2 = ensure_uncompressed_model(&gz, &out).unwrap();
        assert_eq!(std::fs::read(&p2).unwrap(), b"version-2-longer-model-payload-data");
    }
}
