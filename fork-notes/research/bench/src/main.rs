//! vt-bench: time voxtype's own WhisperTranscriber on a fixed corpus.
//!
//! Loads the model once (like the daemon), warms up, then transcribes every
//! clip in the manifest `--reps` times, printing one JSON object per run.
//!
//! Usage: vt-bench --manifest corpus/manifest.json --whisper-toml '<toml body>' [--reps 5]
//! The TOML body is the `[whisper]` table, e.g. `model = "/path/x.bin"\nflash_attention = true`.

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
    reader
        .samples::<i16>()
        .map(|s| s.unwrap() as f32 / 32768.0)
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .map(|i| args[i + 1].clone())
    };
    let manifest_path = PathBuf::from(arg("--manifest").expect("--manifest"));
    let whisper_toml = arg("--whisper-toml").unwrap_or_default();
    let reps: usize = arg("--reps").map(|s| s.parse().unwrap()).unwrap_or(5);
    let only: Option<Vec<String>> = arg("--clips").map(|s| s.split(',').map(String::from).collect());

    let config: WhisperConfig = toml::from_str(&whisper_toml).expect("parse --whisper-toml");
    let root = manifest_path.parent().unwrap().parent().unwrap().to_path_buf();
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();

    let t = Instant::now();
    let transcriber = WhisperTranscriber::new(&config).expect("load model");
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    println!("{}", serde_json::json!({"event": "load", "ms": load_ms}));

    let clips: Vec<(String, f64, Vec<f32>)> = manifest
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| only.as_ref().map_or(true, |o| o.contains(&c["name"].as_str().unwrap().to_string())))
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_string(),
                c["seconds"].as_f64().unwrap(),
                read_wav(&root.join(c["file"].as_str().unwrap())),
            )
        })
        .collect();

    // Warm-up: first GPU dispatches compile pipelines / fault in buffers.
    for _ in 0..2 {
        transcriber.transcribe(&clips[0].2).ok();
    }

    // Optional idle gap before each run (ms) so the GPU drops back to idle clocks,
    // like a real dictation that starts after you've been talking for a while.
    // VT_EAGER=1: chunk like the daemon's eager mode (eager_chunk_secs/overlap from the TOML).
    // ms then covers every chunk run back to back, so it is not key-up latency.
    let eager = std::env::var("VT_EAGER").ok().map(|_| EagerConfig::from_whisper_config(&config));
    let gap_ms: u64 = std::env::var("VT_GAP_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    for rep in 0..reps {
        for (name, seconds, samples) in &clips {
            if gap_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(gap_ms));
            }
            let t = Instant::now();
            let (text, tail_ms, stitch_us) = match &eager {
                Some(cfg) => transcribe_eager(&transcriber, samples, cfg),
                None => (transcriber.transcribe(samples).unwrap_or_default(), 0.0, 0.0),
            };
            let ms = t.elapsed().as_secs_f64() * 1e3;
            println!(
                "{}",
                serde_json::json!({"event": "run", "clip": name, "seconds": seconds,
                                   "rep": rep, "ms": ms, "tail_ms": tail_ms,
                                   "stitch_us": stitch_us, "text": text})
            );
        }
    }
}

/// Same chunk / tail / stitch steps as the daemon's eager path (daemon.rs finish_eager_recording).
/// Returns (text, ms for the tail transcription = key-up cost, µs spent stitching).
fn transcribe_eager(t: &WhisperTranscriber, audio: &[f32], cfg: &EagerConfig) -> (String, f64, f64) {
    #[cfg(feature = "seam")]
    let (ranges, tail_start) = {
        let r = eager::chunk_ranges(audio, cfg);
        let ts = eager::tail_start(audio, r.len(), cfg);
        (r, ts)
    };
    #[cfg(not(feature = "seam"))]
    let (ranges, tail_start) = {
        let n = eager::count_complete_chunks(audio.len(), cfg);
        let r: Vec<(usize, usize)> =
            (0..n).map(|i| (i * cfg.stride_samples(), i * cfg.stride_samples() + cfg.chunk_samples())).collect();
        (r, (n * cfg.stride_samples()).min(audio.len()))
    };
    let mut results: Vec<ChunkResult> = ranges
        .iter()
        .enumerate()
        .map(|(i, &(s, e))| ChunkResult { text: t.transcribe(&audio[s..e]).unwrap_or_default(), chunk_index: i })
        .collect();
    let tail = &audio[tail_start..];
    let mut tail_ms = 0.0;
    if tail.len() as f32 / 16000.0 >= 0.3 {
        let start = Instant::now();
        results.push(ChunkResult { text: t.transcribe(tail).unwrap_or_default(), chunk_index: ranges.len() });
        tail_ms = start.elapsed().as_secs_f64() * 1e3;
    }
    let start = Instant::now();
    let text = eager::combine_chunk_results(results);
    (text, tail_ms, start.elapsed().as_secs_f64() * 1e6)
}
