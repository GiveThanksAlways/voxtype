//! Eager input processing module
//!
//! Handles chunking audio during recording and processing chunks in parallel
//! with continued recording. This reduces perceived latency on slower machines.
//!
//! The basic approach:
//! 1. During recording, split audio into fixed-size chunks with small overlaps
//! 2. As each chunk is ready, spawn a transcription task for it
//! 3. Continue recording while transcription runs in parallel
//! 4. At the end, combine all chunk results, deduplicating at boundaries

use crate::state::ChunkResult;

/// Configuration for eager processing
#[derive(Debug, Clone)]
pub struct EagerConfig {
    /// Duration of each chunk in seconds
    pub chunk_secs: f32,
    /// Overlap between adjacent chunks in seconds
    pub overlap_secs: f32,
    /// Sample rate (assumed 16kHz for whisper)
    pub sample_rate: u32,
}

impl EagerConfig {
    /// Create config from whisper config settings
    pub fn from_whisper_config(config: &crate::config::WhisperConfig) -> Self {
        Self {
            chunk_secs: config.eager_chunk_secs,
            overlap_secs: config.eager_overlap_secs,
            sample_rate: 16000, // Whisper expects 16kHz
        }
    }

    /// Get chunk size in samples
    pub fn chunk_samples(&self) -> usize {
        (self.chunk_secs * self.sample_rate as f32) as usize
    }

    /// Get overlap size in samples
    pub fn overlap_samples(&self) -> usize {
        (self.overlap_secs * self.sample_rate as f32) as usize
    }

    /// Get the stride between chunk starts (chunk - overlap)
    pub fn stride_samples(&self) -> usize {
        self.chunk_samples().saturating_sub(self.overlap_samples())
    }
}

/// How far back from `chunk_secs` a chunk may end early to land on a pause.
pub const CUT_SEARCH_SECS: f32 = 6.0;
/// Window and hop for finding the quietest spot (100 ms / 10 ms at 16 kHz).
const CUT_WINDOW_SAMPLES: usize = 1600;
const CUT_HOP_SAMPLES: usize = 160;

/// Sample ranges `(start, end)` of every chunk that can be sent now.
///
/// Each chunk ends at the quietest 100 ms between `chunk_secs - CUT_SEARCH_SECS`
/// and `chunk_secs`, so a cut rarely lands mid-word. The next chunk starts
/// `overlap_secs` before that cut. A chunk's range depends only on audio up to its
/// latest possible end, so ranges already sent never move as more audio arrives.
pub fn chunk_ranges(audio: &[f32], config: &EagerConfig) -> Vec<(usize, usize)> {
    let max_len = config.chunk_samples();
    let search = (CUT_SEARCH_SECS * config.sample_rate as f32) as usize;
    let min_len = max_len.saturating_sub(search).max(config.overlap_samples() + 1);
    let mut ranges = Vec::new();
    let mut start = 0;
    while max_len > config.overlap_samples() && start + max_len <= audio.len() {
        let end = quietest_cut(audio, start + min_len, start + max_len);
        ranges.push((start, end));
        start = end - config.overlap_samples();
    }
    ranges
}

/// Where the next transcription should start after `chunks_sent` chunks.
pub fn tail_start(audio: &[f32], chunks_sent: usize, config: &EagerConfig) -> usize {
    match chunks_sent.checked_sub(1) {
        Some(last) => chunk_ranges(audio, config)
            .get(last)
            .map_or(audio.len(), |&(_, end)| end - config.overlap_samples()),
        None => 0,
    }
}

/// Middle of the lowest-energy window in `audio[lo..hi]`; later wins on ties.
fn quietest_cut(audio: &[f32], lo: usize, hi: usize) -> usize {
    if hi < lo + CUT_WINDOW_SAMPLES {
        return hi;
    }
    let mut energy: f32 = audio[lo..lo + CUT_WINDOW_SAMPLES].iter().map(|x| x * x).sum();
    let mut best = (energy, lo + CUT_WINDOW_SAMPLES / 2);
    let mut s = lo;
    while s + CUT_HOP_SAMPLES + CUT_WINDOW_SAMPLES <= hi {
        let out: f32 = audio[s..s + CUT_HOP_SAMPLES].iter().map(|x| x * x).sum();
        let inn: f32 = audio[s + CUT_WINDOW_SAMPLES..s + CUT_WINDOW_SAMPLES + CUT_HOP_SAMPLES]
            .iter()
            .map(|x| x * x)
            .sum();
        energy = (energy - out + inn).max(0.0);
        s += CUT_HOP_SAMPLES;
        if energy <= best.0 {
            best = (energy, s + CUT_WINDOW_SAMPLES / 2);
        }
    }
    best.1
}

/// Extract a chunk from accumulated audio for transcription.
/// Returns None if there isn't enough audio for the requested chunk yet.
///
/// # Arguments
/// * `accumulated` - All audio samples collected so far
/// * `chunk_index` - Which chunk to extract (0-based)
/// * `config` - Eager processing configuration
///
/// # Returns
/// * `Some(Vec<f32>)` - The audio chunk to transcribe
/// * `None` - Not enough audio yet for this chunk
pub fn extract_chunk(
    accumulated: &[f32],
    chunk_index: usize,
    config: &EagerConfig,
) -> Option<Vec<f32>> {
    let chunk_size = config.chunk_samples();
    let stride = config.stride_samples();

    // Calculate chunk boundaries
    let start = chunk_index * stride;
    let end = start + chunk_size;

    // Check if we have enough samples
    if end > accumulated.len() {
        return None;
    }

    Some(accumulated[start..end].to_vec())
}

/// Check how many complete chunks are available in the accumulated audio.
/// A chunk is "complete" when we have enough samples to extract it plus
/// the overlap for the next chunk (so we don't cut off mid-word).
///
/// # Arguments
/// * `accumulated_len` - Number of samples accumulated so far
/// * `config` - Eager processing configuration
///
/// # Returns
/// Number of complete chunks available
pub fn count_complete_chunks(accumulated_len: usize, config: &EagerConfig) -> usize {
    let stride = config.stride_samples();
    let chunk_size = config.chunk_samples();

    if accumulated_len < chunk_size {
        return 0;
    }

    // Number of chunks where we have the full chunk + overlap for boundary handling
    let available_after_first = accumulated_len.saturating_sub(chunk_size);
    1 + available_after_first / stride
}

/// Combine transcription results from multiple chunks, handling duplicates
/// at chunk boundaries.
///
/// # Arguments
/// * `results` - Vector of chunk results (may be in any order)
///
/// # Returns
/// Combined transcription text with duplicates at boundaries removed
pub fn combine_chunk_results(mut results: Vec<ChunkResult>) -> String {
    if results.is_empty() {
        return String::new();
    }

    // Sort by chunk index to ensure correct order
    results.sort_by_key(|r| r.chunk_index);

    if results.len() == 1 {
        return results[0].text.clone();
    }

    let mut combined = String::new();
    for result in &results {
        combined = stitch(&combined, &result.text);
    }

    combined.trim().to_string()
}

/// How many words at each side of a seam are searched for the shared overlap.
const STITCH_WINDOW: usize = 12;
/// Words at the end of the earlier chunk that may be dropped as cut-off junk.
const MAX_PREV_TRAILING: usize = 6;

fn norm_word(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Equal ignoring case/punctuation, or the same word with a short suffix (cable/cables).
fn same_word(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.chars().count() >= 4 && long.starts_with(short) && long.len() - short.len() <= 2)
}

/// Join `new_text` onto `previous`, transcribing the shared overlap only once.
///
/// Finds the longest run of matching words between the last `STITCH_WINDOW` words of
/// `previous` and the first `STITCH_WINDOW` of `new_text`. Words of `previous` after
/// that run (the cut-off end of its chunk) and of `new_text` before it are dropped,
/// and the run itself is taken from `new_text`, where it sits mid-chunk.
fn stitch(previous: &str, new_text: &str) -> String {
    let prev: Vec<&str> = previous.split_whitespace().collect();
    let new: Vec<&str> = new_text.split_whitespace().collect();
    let join = |p: &[&str], n: &[&str]| p.iter().chain(n).copied().collect::<Vec<_>>().join(" ");
    if prev.is_empty() || new.is_empty() {
        return join(&prev, &new);
    }

    let p0 = prev.len().saturating_sub(STITCH_WINDOW);
    let pw: Vec<String> = prev[p0..].iter().map(|w| norm_word(w)).collect();
    // The run may start only within the first STITCH_WINDOW new words, but may run past them.
    let nw: Vec<String> = new.iter().map(|w| norm_word(w)).collect();

    // (run length, start in pw, start in nw)
    let mut best: Option<(usize, usize, usize)> = None;
    for i in 0..pw.len() {
        for j in 0..nw.len().min(STITCH_WINDOW) {
            let mut k = 0;
            while i + k < pw.len() && j + k < nw.len() && same_word(&pw[i + k], &nw[j + k]) {
                k += 1;
            }
            let trailing = pw.len() - (i + k);
            // A lone word only counts right at the seam; anything else is too likely chance.
            let ok = k >= 2 || (k == 1 && trailing == 0 && j == 0);
            if ok && trailing <= MAX_PREV_TRAILING && best.map_or(true, |(bk, _, _)| k > bk) {
                best = Some((k, i, j));
            }
        }
    }

    match best {
        Some((_, i, j)) => join(&prev[..p0 + i], &new[j..]),
        None => join(&prev, &new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> EagerConfig {
        EagerConfig {
            chunk_secs: 5.0,
            overlap_secs: 0.5,
            sample_rate: 16000,
        }
    }

    #[test]
    fn test_chunk_samples() {
        let config = test_config();
        assert_eq!(config.chunk_samples(), 80000); // 5 seconds * 16000 Hz
        assert_eq!(config.overlap_samples(), 8000); // 0.5 seconds * 16000 Hz
        assert_eq!(config.stride_samples(), 72000); // chunk - overlap
    }

    #[test]
    fn test_count_complete_chunks_empty() {
        let config = test_config();
        assert_eq!(count_complete_chunks(0, &config), 0);
    }

    #[test]
    fn test_count_complete_chunks_less_than_one() {
        let config = test_config();
        // Less than one chunk
        assert_eq!(count_complete_chunks(40000, &config), 0);
    }

    #[test]
    fn test_count_complete_chunks_one() {
        let config = test_config();
        // Exactly one chunk
        assert_eq!(count_complete_chunks(80000, &config), 1);
    }

    #[test]
    fn test_count_complete_chunks_multiple() {
        let config = test_config();
        // First chunk (80000) + stride for second (72000) = 152000
        assert_eq!(count_complete_chunks(152000, &config), 2);
        // First chunk + 2 strides = 224000
        assert_eq!(count_complete_chunks(224000, &config), 3);
    }

    #[test]
    fn test_count_complete_chunks_twelve_seconds() {
        let config = test_config();
        let audio_len = 192000;
        assert_eq!(count_complete_chunks(audio_len, &config), 2);
    }

    #[test]
    fn test_extract_chunk_insufficient_data() {
        let config = test_config();
        let audio = vec![0.0; 40000]; // Less than one chunk
        assert!(extract_chunk(&audio, 0, &config).is_none());
    }

    #[test]
    fn test_extract_chunk_first() {
        let config = test_config();
        let audio: Vec<f32> = (0..100000).map(|i| i as f32).collect();
        let chunk = extract_chunk(&audio, 0, &config).unwrap();
        assert_eq!(chunk.len(), 80000);
        assert_eq!(chunk[0], 0.0);
    }

    #[test]
    fn test_extract_chunk_second() {
        let config = test_config();
        let audio: Vec<f32> = (0..200000).map(|i| i as f32).collect();
        let chunk = extract_chunk(&audio, 1, &config).unwrap();
        assert_eq!(chunk.len(), 80000);
        // Second chunk starts at stride (72000)
        assert_eq!(chunk[0], 72000.0);
    }

    #[test]
    fn test_extract_chunk_ranges_for_twelve_seconds_audio() {
        let config = test_config();
        let audio: Vec<f32> = (0..192000).map(|i| i as f32).collect();

        let chunk0 = extract_chunk(&audio, 0, &config).unwrap();
        assert_eq!(chunk0.len(), 80000);
        assert_eq!(chunk0[0], 0.0);
        assert_eq!(chunk0[79999], 79999.0);

        let chunk1 = extract_chunk(&audio, 1, &config).unwrap();
        assert_eq!(chunk1.len(), 80000);
        assert_eq!(chunk1[0], 72000.0);
        assert_eq!(chunk1[79999], 151999.0);
    }

    #[test]
    fn test_stitch_no_overlap() {
        assert_eq!(stitch("hello world", "foo bar"), "hello world foo bar");
    }

    #[test]
    fn test_stitch_single_word_at_seam() {
        assert_eq!(stitch("hello world", "world foo bar"), "hello world foo bar");
    }

    #[test]
    fn test_stitch_ignores_case_and_punctuation() {
        assert_eq!(
            stitch("I don't want to test too much, but...", "I don't want to test too much, but whatever"),
            "I don't want to test too much, but whatever"
        );
    }

    #[test]
    fn test_stitch_going_to_vs_gonna() {
        assert_eq!(
            stitch("Yeah, I'm going to kind of", "I'm gonna kind of pause and keep talking."),
            "Yeah, I'm going to kind of pause and keep talking."
        );
    }

    #[test]
    fn test_stitch_drops_cut_off_word() {
        // Real seam: the earlier chunk's last word was cut ("cable" for "cables").
        assert_eq!(
            stitch("If it all works, I might even clean up the cable.", "I might even clean up the cables. Probably not though."),
            "If it all works, I might even clean up the cables. Probably not though."
        );
    }

    #[test]
    fn test_stitch_drops_junk_on_both_sides() {
        // Real seam: both chunks invented words around the cut.
        assert_eq!(
            stitch(
                "a fixed address so I could stop guessing where through the day I was.",
                "I also added a voice to the address so I could stop guessing where things were."
            ),
            "a fixed address so I could stop guessing where things were."
        );
    }

    #[test]
    fn test_stitch_empty_sides() {
        assert_eq!(stitch("", "hello world"), "hello world");
        assert_eq!(stitch("hello world", ""), "hello world");
    }

    #[test]
    fn test_chunk_ranges_cut_at_pause() {
        let config = EagerConfig { chunk_secs: 28.0, overlap_secs: 2.0, sample_rate: 16000 };
        // 60 s of "speech" with a silent gap at 24.0-24.3 s
        let mut audio = vec![0.5f32; 60 * 16000];
        audio[24 * 16000..(24 * 16000 + 4800)].iter_mut().for_each(|x| *x = 0.0);
        let ranges = chunk_ranges(&audio, &config);
        let (s0, e0) = ranges[0];
        assert_eq!(s0, 0);
        assert!((24 * 16000..24 * 16000 + 4800).contains(&e0), "cut at {e0}");
        assert_eq!(ranges[1].0, e0 - 32000);
        // No pause in the second window: cut at the latest point (28 s after start).
        assert!(ranges[1].1 <= ranges[1].0 + 28 * 16000);
        assert_eq!(tail_start(&audio, 2, &config), ranges[1].1 - 32000);
        assert_eq!(tail_start(&audio, 0, &config), 0);
    }

    #[test]
    fn test_combine_chunk_results_empty() {
        let results: Vec<ChunkResult> = vec![];
        assert_eq!(combine_chunk_results(results), "");
    }

    #[test]
    fn test_combine_chunk_results_single() {
        let results = vec![ChunkResult {
            text: "hello world".to_string(),
            chunk_index: 0,
        }];
        assert_eq!(combine_chunk_results(results), "hello world");
    }

    #[test]
    fn test_combine_chunk_results_multiple_no_overlap() {
        let results = vec![
            ChunkResult {
                text: "hello world".to_string(),
                chunk_index: 0,
            },
            ChunkResult {
                text: "foo bar".to_string(),
                chunk_index: 1,
            },
        ];
        assert_eq!(combine_chunk_results(results), "hello world foo bar");
    }

    #[test]
    fn test_combine_chunk_results_with_overlap() {
        let results = vec![
            ChunkResult {
                text: "hello world foo".to_string(),
                chunk_index: 0,
            },
            ChunkResult {
                text: "foo bar baz".to_string(),
                chunk_index: 1,
            },
        ];
        assert_eq!(combine_chunk_results(results), "hello world foo bar baz");
    }

    #[test]
    fn test_combine_chunk_results_deduplicates_overlap_boundary() {
        let results = vec![
            ChunkResult {
                text: "we should deploy this now".to_string(),
                chunk_index: 0,
            },
            ChunkResult {
                text: "deploy this now please".to_string(),
                chunk_index: 1,
            },
        ];

        assert_eq!(
            combine_chunk_results(results),
            "we should deploy this now please"
        );
    }

    #[test]
    fn test_combine_chunk_results_out_of_order() {
        // Results can arrive out of order; they should be sorted by chunk_index
        let results = vec![
            ChunkResult {
                text: "bar baz".to_string(),
                chunk_index: 1,
            },
            ChunkResult {
                text: "hello world bar".to_string(),
                chunk_index: 0,
            },
        ];
        assert_eq!(combine_chunk_results(results), "hello world bar baz");
    }

    #[test]
    fn test_combine_chunk_results_three_chunks() {
        let results = vec![
            ChunkResult {
                text: "one two three".to_string(),
                chunk_index: 0,
            },
            ChunkResult {
                text: "three four five".to_string(),
                chunk_index: 1,
            },
            ChunkResult {
                text: "five six seven".to_string(),
                chunk_index: 2,
            },
        ];
        assert_eq!(
            combine_chunk_results(results),
            "one two three four five six seven"
        );
    }
}
