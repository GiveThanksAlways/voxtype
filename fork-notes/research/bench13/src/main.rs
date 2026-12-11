//! vt-bench13: vt-bench for voxtype v1.3.x. Times voxtype's own WhisperTranscriber on a
//! fixed corpus, optionally running the daemon's eager chunk / tail / combine steps.
//!
//! Usage: vt-bench13 --manifest corpus/manifest.json --whisper-toml '<toml body>' [--reps 1] [--clips a,b]
//! VT_EAGER=1 chunks like the daemon's eager path (eager_chunk_secs / eager_overlap_secs from the TOML).
//! Build with `--features merged` against the merged branch, without it against stock v1.3.2.

use std::path::{Path, PathBuf};
use std::time::Instant;

use voxtype::config::WhisperConfig;
use voxtype::eager::{self, EagerConfig};
use voxtype::state::ChunkResult;
use voxtype::transcribe::whisper::WhisperTranscriber;
use voxtype::transcribe::Transcriber;

fn read_wav(path: &Path) -> Vec<f32> {
    let mut reader = hound::WavReader::open(path).expect("open wav");
    let spec = reader.spec();
    assert_eq!(spec.sample_rate, 16000, "{path:?} must be 16 kHz");
    assert_eq!(spec.channels, 1, "{path:?} must be mono");
    reader.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let manifest_path = PathBuf::from(arg("--manifest").expect("--manifest"));
    let whisper_toml = arg("--whisper-toml").unwrap_or_default();
    let reps: usize = arg("--reps").map(|s| s.parse().unwrap()).unwrap_or(1);
    let only: Option<Vec<String>> = arg("--clips").map(|s| s.split(',').map(String::from).collect());

    let config: WhisperConfig = toml::from_str(&whisper_toml).expect("parse --whisper-toml");
    let root = manifest_path.parent().unwrap().parent().unwrap().to_path_buf();
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();

    let t = Instant::now();
    let transcriber = WhisperTranscriber::new(&config).expect("load model");
    println!("{}", serde_json::json!({"event": "load", "ms": t.elapsed().as_secs_f64() * 1e3}));

    let clips: Vec<(String, f64, Vec<f32>)> = manifest
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| only.as_ref().is_none_or(|o| o.contains(&c["name"].as_str().unwrap().to_string())))
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_string(),
                c["seconds"].as_f64().unwrap(),
                read_wav(&root.join(c["file"].as_str().unwrap())),
            )
        })
        .collect();

    for _ in 0..2 {
        transcriber.transcribe(&clips[0].2).ok();
    }

    let eager = std::env::var("VT_EAGER").ok().map(|_| EagerConfig::from_whisper_config(&config));
    for rep in 0..reps {
        for (name, seconds, samples) in &clips {
            let t = Instant::now();
            let (text, tail_ms, chunks) = match &eager {
                Some(cfg) => transcribe_eager(&transcriber, samples, cfg),
                None => (transcriber.transcribe(samples).unwrap_or_default(), 0.0, vec![]),
            };
            let ms = t.elapsed().as_secs_f64() * 1e3;
            println!(
                "{}",
                serde_json::json!({"event": "run", "clip": name, "seconds": seconds, "rep": rep,
                                   "ms": ms, "tail_ms": tail_ms, "chunks": chunks, "text": text})
            );
        }
    }
}

/// Same chunk / tail / combine steps as the daemon's eager path (daemon.rs), minus VAD gating.
/// Returns (text, ms for the tail = key-up cost, chunk ranges in seconds).
fn transcribe_eager(t: &WhisperTranscriber, audio: &[f32], cfg: &EagerConfig) -> (String, f64, Vec<(f64, f64)>) {
    let boundaries = eager::chunk_boundaries(audio, cfg);
    #[cfg(feature = "merged")]
    let (range, tail_start) = (
        |i| eager::chunk_range(&boundaries, i, cfg),
        eager::tail_start(&boundaries, boundaries.len(), cfg),
    );
    #[cfg(not(feature = "merged"))]
    let (range, tail_start) = (
        |i| eager::chunk_range(&boundaries, i),
        eager::tail_start(&boundaries, boundaries.len()),
    );
    let ranges: Vec<(usize, usize)> = (0..boundaries.len()).map(|i| range(i).unwrap()).collect();
    let mut results: Vec<ChunkResult> = ranges
        .iter()
        .enumerate()
        .map(|(i, &(s, e))| ChunkResult { text: t.transcribe(&audio[s..e]).unwrap_or_default(), chunk_index: i })
        .collect();
    let mut tail_ms = 0.0;
    if audio.len().saturating_sub(tail_start) >= 4800 {
        let start = Instant::now();
        results.push(ChunkResult {
            text: t.transcribe(&audio[tail_start..]).unwrap_or_default(),
            chunk_index: ranges.len(),
        });
        tail_ms = start.elapsed().as_secs_f64() * 1e3;
    }
    #[cfg(feature = "merged")]
    let text = eager::combine_chunk_results(results, cfg);
    #[cfg(not(feature = "merged"))]
    let text = eager::combine_chunk_results(results);
    let secs = |x: usize| x as f64 / 16000.0;
    (text, tail_ms, ranges.iter().map(|&(s, e)| (secs(s), secs(e))).collect())
}
