//! Eager input processing module
//!
//! Handles chunking audio during recording and processing chunks in parallel
//! with continued recording. This reduces perceived latency on slower machines.
//!
//! The basic approach:
//! 1. During recording, cut the audio into consecutive chunks. Each cut lands
//!    in the quietest stretch of a search window that ends at the nominal
//!    chunk length (up to 6s long, at most half a chunk), so it falls in a
//!    pause between words rather than through one.
//! 2. With `eager_overlap_secs > 0`, the next chunk starts that much before
//!    the cut, so a word near the cut is heard whole by at least one chunk.
//! 3. As each chunk is ready, spawn a transcription task for it
//! 4. Continue recording while transcription runs in parallel
//! 5. At the end, transcribe the tail and join the chunk texts in order. Where
//!    chunks overlap, the text both transcribed is found with a fuzzy word
//!    match (case, punctuation and short suffixes ignored) and kept once.
//!    Where they don't (no overlap, or no match), the texts are concatenated
//!    and punctuation the engine added only because of the cut is smoothed.
//!
//! With `eager_overlap_secs = 0` chunks are disjoint and nothing is
//! deduplicated, so a word the speaker really said twice is always kept.

use crate::state::ChunkResult;

/// Length of the energy frames used to find a quiet cut point (20ms at 16kHz).
const FRAME_SAMPLES: usize = 320;

/// Longest stretch before the nominal boundary searched for a quiet cut.
/// Long enough that continuous speech almost always contains a real pause
/// somewhere in the window (28s chunks are cut between 22s and 28s).
const MAX_SEARCH_SECS: f32 = 6.0;

/// Configuration for eager processing
#[derive(Debug, Clone)]
pub struct EagerConfig {
    /// Nominal duration of each chunk in seconds. Actual chunks end at the
    /// quietest point within the search window before this length.
    pub chunk_secs: f32,
    /// How far each chunk reaches back before the previous cut, in seconds.
    /// 0 makes chunks disjoint.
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

    /// Get nominal chunk size in samples
    pub fn chunk_samples(&self) -> usize {
        ((self.chunk_secs * self.sample_rate as f32) as usize).max(FRAME_SAMPLES)
    }

    /// Samples before the nominal boundary searched for the quietest cut:
    /// up to 6s, never more than half a chunk.
    pub fn search_samples(&self) -> usize {
        let max = (MAX_SEARCH_SECS * self.sample_rate as f32) as usize;
        max.min(self.chunk_samples() / 2)
    }

    /// Overlap in samples, capped at half the shortest possible chunk so
    /// every chunk still moves the recording forward.
    pub fn overlap_samples(&self) -> usize {
        let wanted = (self.overlap_secs.max(0.0) * self.sample_rate as f32) as usize;
        wanted.min((self.chunk_samples() - self.search_samples()) / 2)
    }
}

/// Mean energy of each `FRAME_SAMPLES` frame in `audio[lo..hi]`, as
/// `(frame_start, mean_square)`. A trailing partial frame is ignored.
fn frame_energies(audio: &[f32], lo: usize, hi: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
    (lo..hi.saturating_sub(FRAME_SAMPLES - 1))
        .step_by(FRAME_SAMPLES)
        .map(move |start| {
            let frame = &audio[start..start + FRAME_SAMPLES];
            let energy = frame.iter().map(|s| s * s).sum::<f32>() / FRAME_SAMPLES as f32;
            (start, energy)
        })
}

/// Frames in the quiet stretch a cut must sit in (120ms). A single quiet
/// frame is not enough: the closure of a stop consonant ("dicta|tion") is
/// near-silent for 30-80ms, and cutting there splits the word. A pause
/// between words lasts longer.
const QUIET_SPAN_FRAMES: usize = 6;

/// The cut point inside `audio[lo..hi]`: the middle of its quietest
/// `QUIET_SPAN_FRAMES`-frame stretch (fewer if the window is shorter). Ties
/// go to the latest stretch so chunks stay as close to nominal length as the
/// audio allows. Falls back to `hi` when the window holds no full frame.
fn quietest_cut(audio: &[f32], lo: usize, hi: usize) -> usize {
    let frames: Vec<(usize, f32)> = frame_energies(audio, lo, hi).collect();
    if frames.is_empty() {
        return hi;
    }
    let span = QUIET_SPAN_FRAMES.min(frames.len());
    // At most ~300 frames in a 6s window, so summing each stretch directly
    // is cheap and avoids running-sum drift deciding ties.
    let mut best = (0, f32::INFINITY);
    for i in 0..=frames.len() - span {
        let sum: f32 = frames[i..i + span].iter().map(|(_, e)| e).sum();
        if sum <= best.1 {
            best = (i, sum);
        }
    }
    let first = frames[best.0].0;
    let last = frames[best.0 + span - 1].0 + FRAME_SAMPLES;
    (first + last) / 2
}

/// End positions (cuts) of every complete chunk in `audio`. Chunk `k` ends
/// at `boundaries[k]` and starts `overlap_samples` before `boundaries[k-1]`
/// (chunk 0 starts at 0); see [`chunk_range`].
///
/// A boundary depends only on the audio before it, so the result for a
/// shorter prefix of the same recording is always a prefix of the result for
/// the longer one. That lets the daemon recompute boundaries on every poll
/// and trust that chunks it already sent keep the same bounds.
pub fn chunk_boundaries(audio: &[f32], config: &EagerConfig) -> Vec<usize> {
    let chunk = config.chunk_samples();
    let search = config.search_samples();
    let overlap = config.overlap_samples();
    let mut boundaries = Vec::new();
    let mut start = 0;
    while start + chunk <= audio.len() {
        let nominal = start + chunk;
        let cut = quietest_cut(audio, nominal - search, nominal);
        boundaries.push(cut);
        start = cut - overlap;
    }
    boundaries
}

/// Sample range of chunk `index`, or None if that chunk isn't complete yet.
pub fn chunk_range(boundaries: &[usize], index: usize, config: &EagerConfig) -> Option<(usize, usize)> {
    let end = *boundaries.get(index)?;
    let start = match index {
        0 => 0,
        i => boundaries[i - 1].saturating_sub(config.overlap_samples()),
    };
    Some((start, end))
}

/// Where the tail begins once `chunks_sent` chunks have been transcribed.
pub fn tail_start(boundaries: &[usize], chunks_sent: usize, config: &EagerConfig) -> usize {
    match chunks_sent {
        0 => 0,
        n => boundaries
            .get(n - 1)
            .map_or(0, |cut| cut.saturating_sub(config.overlap_samples())),
    }
}

/// Join transcription results from multiple chunks in chunk order.
///
/// When chunks overlap, each seam is joined with [`find_overlap`], which keeps
/// the words both chunks transcribed once. Seams without overlap (or where
/// no shared words are found) are concatenated, with punctuation the engine
/// added only because of the cut smoothed away (see `smooth_boundary`).
/// Empty chunks (silence, failures) are skipped without leaving a double space.
///
/// # Arguments
/// * `results` - Vector of chunk results (may be in any order)
/// * `config` - The eager config the chunks were cut with
///
/// # Returns
/// Combined transcription text
pub fn combine_chunk_results(mut results: Vec<ChunkResult>, config: &EagerConfig) -> String {
    results.sort_by_key(|r| r.chunk_index);
    let overlapping = config.overlap_samples() > 0;
    let mut combined = String::new();
    for text in results.iter().map(|r| r.text.trim()).filter(|t| !t.is_empty()) {
        if combined.is_empty() {
            combined = text.to_string();
            continue;
        }
        if overlapping {
            if let Some((prev_end, next_start)) = find_overlap(&combined, text) {
                combined.truncate(prev_end);
                let rest = &text[next_start..];
                combined = [combined.trim_end(), rest].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
                continue;
            }
        }
        let mut next = text.to_string();
        smooth_boundary(&mut combined, &mut next);
        combined.push(' ');
        combined.push_str(&next);
    }
    combined
}

/// How many words at each side of a seam are searched for the shared overlap.
const STITCH_WINDOW: usize = 12;
/// Words at the end of the earlier chunk that may be dropped as cut-off junk.
const MAX_PREV_TRAILING: usize = 6;

/// Byte ranges of the whitespace-separated words in `s`.
fn word_spans(s: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(st)) => {
                spans.push((st, i));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(st) = start {
        spans.push((st, s.len()));
    }
    spans
}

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

/// Find the text two overlapping chunks both transcribed.
///
/// Looks for the longest run of matching words between the last
/// `STITCH_WINDOW` words of `previous` and a run starting within the first
/// `STITCH_WINDOW` words of `next`. Returns `(prev_end, next_start)`: keep
/// `previous[..prev_end]` and `next[next_start..]`. The run is taken from
/// `next`, where it sits mid-chunk, and the words of `previous` after it (the
/// cut-off end of its chunk) and of `next` before it are dropped. None when
/// no convincing run is found.
fn find_overlap(previous: &str, next: &str) -> Option<(usize, usize)> {
    let prev = word_spans(previous);
    let new = word_spans(next);
    if prev.is_empty() || new.is_empty() {
        return None;
    }
    let p0 = prev.len().saturating_sub(STITCH_WINDOW);
    let pw: Vec<String> = prev[p0..].iter().map(|&(a, b)| norm_word(&previous[a..b])).collect();
    // The run may start only within the first STITCH_WINDOW new words, but may run past them.
    let nw: Vec<String> = new.iter().map(|&(a, b)| norm_word(&next[a..b])).collect();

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
            if ok && trailing <= MAX_PREV_TRAILING && best.is_none_or(|(bk, _, _)| k > bk) {
                best = Some((k, i, j));
            }
        }
    }
    let (_, i, j) = best?;
    Some((prev[p0 + i].0, new[j].0))
}

/// Common words an engine capitalizes only because it saw them at the start
/// of a chunk. Proper nouns and acronyms can't be told apart from these by
/// casing, so anything not listed is left alone.
const SENTENCE_START_WORDS: &[&str] = &[
    "The", "A", "An", "And", "But", "Or", "So", "To", "Of", "In", "On", "At", "For", "With", "As",
    "It", "Is", "Was", "Are", "Be", "That", "This", "Then", "There", "We", "You", "They", "He",
    "She", "If", "Not", "What", "Which", "Who", "When", "Where", "How",
];

/// Abbreviations whose trailing period is part of the word.
const ABBREVIATIONS: &[&str] = &[
    "Mr.", "Mrs.", "Ms.", "Dr.", "St.", "Jr.", "Sr.", "vs.", "etc.",
];

/// Undo punctuation an engine added only because a chunk was cut mid-sentence.
///
/// Each chunk is transcribed on its own, so the engine may end it with a
/// period ("the chunk.") or open the next with sentence casing ("The next")
/// even though the speaker never paused. Conservative on purpose: a period
/// goes only when the next chunk continues in lowercase, a capital goes only
/// on a listed function word after an unpunctuated end, and "?", "!",
/// ellipses, abbreviations, "I", acronyms and proper nouns are never touched.
fn smooth_boundary(prev: &mut String, next: &mut String) {
    let Some(first_word) = next.split_whitespace().next() else {
        return;
    };
    let Some(last_word) = prev.split_whitespace().last() else {
        return;
    };
    let next_starts_lowercase = first_word.chars().next().is_some_and(|c| c.is_lowercase());

    // "the chunk." + "boundaries are..." -> "the chunk boundaries are..."
    let stray_period = last_word.ends_with('.')
        && !last_word.ends_with("..")
        // e.g. / U.S.: an internal period means the word owns its period.
        && !last_word[..last_word.len() - 1].contains('.')
        && !ABBREVIATIONS.contains(&last_word);
    if stray_period && next_starts_lowercase {
        prev.pop();
        return;
    }

    // "we moved to" + "The new office" -> "we moved to the new office"
    let prev_unpunctuated = prev.chars().last().is_some_and(|c| c.is_alphanumeric());
    let bare_first = first_word.trim_end_matches(|c: char| !c.is_alphanumeric());
    if prev_unpunctuated && SENTENCE_START_WORDS.contains(&bare_first) {
        let mut chars = next.chars();
        if let Some(c) = chars.next() {
            *next = c.to_lowercase().chain(chars).collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: usize = 16000;

    /// 5s chunks, disjoint (upstream behaviour).
    fn test_config() -> EagerConfig {
        EagerConfig {
            chunk_secs: 5.0,
            overlap_secs: 0.0,
            sample_rate: 16000,
        }
    }

    /// The live setup this module was tuned on: 28s chunks, 2s overlap.
    fn live_config() -> EagerConfig {
        EagerConfig {
            chunk_secs: 28.0,
            overlap_secs: 2.0,
            sample_rate: 16000,
        }
    }

    /// Continuous "speech" (a loud tone) with silent gaps at the given
    /// second offsets, each gap `gap_ms` long.
    fn speech_with_gaps(total_secs: f32, gaps_at: &[f32], gap_ms: usize) -> Vec<f32> {
        let len = (total_secs * SR as f32) as usize;
        let mut audio: Vec<f32> = (0..len).map(|i| 0.5 * (i as f32 * 0.07).sin()).collect();
        for &at in gaps_at {
            let start = (at * SR as f32) as usize;
            let end = (start + gap_ms * SR / 1000).min(len);
            audio[start..end].iter_mut().for_each(|s| *s = 0.0);
        }
        audio
    }

    fn result(text: &str, chunk_index: usize) -> ChunkResult {
        ChunkResult {
            text: text.to_string(),
            chunk_index,
        }
    }

    #[test]
    fn search_window_is_six_seconds_capped_at_half_a_chunk() {
        assert_eq!(live_config().search_samples(), 6 * SR); // 22s-28s
        assert_eq!(test_config().search_samples(), 40000); // half of 5s
        let short = EagerConfig {
            chunk_secs: 2.0,
            overlap_secs: 0.0,
            sample_rate: 16000,
        };
        assert_eq!(short.search_samples(), 16000); // half of 2s
    }

    #[test]
    fn overlap_is_capped_so_chunks_always_advance() {
        assert_eq!(live_config().overlap_samples(), 2 * SR);
        let greedy = EagerConfig {
            chunk_secs: 5.0,
            overlap_secs: 10.0,
            sample_rate: 16000,
        };
        // Shortest chunk is 2.5s, so overlap stops at 1.25s.
        assert_eq!(greedy.overlap_samples(), 20000);
        let audio = speech_with_gaps(60.0, &[], 0);
        let b = chunk_boundaries(&audio, &greedy);
        assert!(b.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn no_boundaries_before_a_full_chunk() {
        let config = test_config();
        assert!(chunk_boundaries(&[], &config).is_empty());
        assert!(chunk_boundaries(&vec![0.1; 4 * SR], &config).is_empty());
    }

    #[test]
    fn cut_lands_in_the_silent_gap_before_the_nominal_boundary() {
        // Gap at 4.2s-4.4s: inside the 2.5s-5.0s search window.
        let audio = speech_with_gaps(7.0, &[4.2], 200);
        let boundaries = chunk_boundaries(&audio, &test_config());
        assert_eq!(boundaries.len(), 1);
        let cut = boundaries[0] as f32 / SR as f32;
        assert!((4.2..4.4).contains(&cut), "cut at {cut}s, expected in the gap");
    }

    #[test]
    fn a_pause_six_seconds_early_is_found_in_long_chunks() {
        // Continuous speech except one pause at 23.0s: upstream's 1.5s window
        // (26.5s-28s) would miss it and cut mid-word.
        let audio = speech_with_gaps(40.0, &[23.0], 200);
        let cut = chunk_boundaries(&audio, &live_config())[0] as f32 / SR as f32;
        assert!((23.0..23.2).contains(&cut), "cut at {cut}s, expected in the pause");
    }

    #[test]
    fn a_short_stop_closure_loses_to_a_real_pause() {
        // A 40ms near-silent dip (the closure inside "dicta|tion") later in
        // the window than a 200ms pause between words: the cut must take the
        // pause, or it splits the word.
        let mut audio = speech_with_gaps(7.0, &[3.8], 200);
        let dip = (4.7 * SR as f32) as usize;
        audio[dip..dip + 40 * SR / 1000].iter_mut().for_each(|s| *s = 0.0);
        let cut = chunk_boundaries(&audio, &test_config())[0] as f32 / SR as f32;
        assert!((3.8..4.0).contains(&cut), "cut at {cut}s, expected in the pause");
    }

    #[test]
    fn a_gap_outside_the_window_is_not_used() {
        // Gap at 1.5s is before the search window (2.5s-5.0s).
        let audio = speech_with_gaps(7.0, &[1.5], 200);
        let cut = chunk_boundaries(&audio, &test_config())[0] as f32 / SR as f32;
        assert!((2.5..=5.0).contains(&cut), "cut at {cut}s");
    }

    #[test]
    fn disjoint_chunks_are_contiguous_and_cover_the_audio_once() {
        let config = test_config();
        let audio = speech_with_gaps(23.0, &[4.6, 9.1, 13.7, 18.0], 150);
        let boundaries = chunk_boundaries(&audio, &config);
        assert!(boundaries.len() >= 3);
        let mut expected_start = 0;
        for i in 0..boundaries.len() {
            let (start, end) = chunk_range(&boundaries, i, &config).unwrap();
            assert_eq!(start, expected_start, "chunk {i} starts where the previous ended");
            assert!(end > start);
            expected_start = end;
        }
        assert_eq!(tail_start(&boundaries, boundaries.len(), &config), expected_start);
        assert!(chunk_range(&boundaries, boundaries.len(), &config).is_none());
    }

    #[test]
    fn overlapping_chunks_reach_back_before_the_previous_cut() {
        let config = live_config();
        let audio = speech_with_gaps(90.0, &[24.0, 49.0, 73.0], 300);
        let b = chunk_boundaries(&audio, &config);
        assert!(b.len() >= 3);
        assert_eq!(chunk_range(&b, 0, &config).unwrap().0, 0);
        for i in 1..b.len() {
            let (start, end) = chunk_range(&b, i, &config).unwrap();
            assert_eq!(start, b[i - 1] - 2 * SR);
            assert!(end - start <= config.chunk_samples());
        }
        assert_eq!(tail_start(&b, b.len(), &config), b[b.len() - 1] - 2 * SR);
    }

    #[test]
    fn boundaries_are_stable_as_audio_grows() {
        // The daemon recomputes boundaries every poll; chunks already sent
        // must keep their bounds when more audio arrives.
        for config in [test_config(), EagerConfig { overlap_secs: 0.5, ..test_config() }] {
            let audio = speech_with_gaps(30.0, &[4.3, 8.8, 12.1, 17.5, 21.9], 120);
            let full = chunk_boundaries(&audio, &config);
            for len in (5 * SR..audio.len()).step_by(SR / 3) {
                let prefix = chunk_boundaries(&audio[..len], &config);
                assert_eq!(&full[..prefix.len()], &prefix[..], "prefix of {len} samples");
            }
        }
    }

    #[test]
    fn continuous_speech_still_cuts_inside_the_window() {
        let audio = speech_with_gaps(11.0, &[], 0);
        let boundaries = chunk_boundaries(&audio, &test_config());
        assert!(boundaries.len() >= 2);
        assert!((2 * SR + SR / 2..=5 * SR).contains(&boundaries[0]));
    }

    #[test]
    fn tail_starts_at_zero_without_chunks() {
        let config = test_config();
        assert_eq!(tail_start(&[], 0, &config), 0);
        assert_eq!(tail_start(&[70000, 150000], 1, &config), 70000);
        assert_eq!(tail_start(&[70000, 150000], 2, &config), 150000);
        let live = live_config();
        assert_eq!(tail_start(&[400000, 800000], 1, &live), 400000 - 32000);
    }

    // --- Joining disjoint chunks (overlap 0) ---

    fn joined(a: &str, b: &str) -> String {
        combine_chunk_results(vec![result(a, 0), result(b, 1)], &test_config())
    }

    #[test]
    fn test_combine_chunk_results_empty() {
        assert_eq!(combine_chunk_results(vec![], &test_config()), "");
        assert_eq!(combine_chunk_results(vec![], &live_config()), "");
    }

    #[test]
    fn test_combine_chunk_results_single() {
        assert_eq!(combine_chunk_results(vec![result("hello world", 0)], &live_config()), "hello world");
    }

    #[test]
    fn combine_joins_disjoint_chunks_in_order() {
        let results = vec![result("foo bar", 1), result("hello world", 0), result("baz", 2)];
        assert_eq!(combine_chunk_results(results, &test_config()), "hello world foo bar baz");
    }

    #[test]
    fn combine_keeps_words_the_speaker_really_repeated_without_overlap() {
        // A word said twice across a disjoint boundary is two words, not a duplicate.
        assert_eq!(joined("I think that", "that is fine"), "I think that that is fine");
        assert_eq!(joined("dictation.", "Dictation works."), "dictation. Dictation works.");
    }

    #[test]
    fn combine_skips_empty_chunks_without_double_spaces() {
        let results = vec![result(" one ", 0), result("", 1), result("  ", 2), result("two", 3)];
        assert_eq!(combine_chunk_results(results.clone(), &test_config()), "one two");
        assert_eq!(combine_chunk_results(results, &live_config()), "one two");
    }

    #[test]
    fn a_period_added_at_a_mid_sentence_cut_is_dropped() {
        assert_eq!(
            joined("left no artifacts at the chunk.", "boundaries this time"),
            "left no artifacts at the chunk boundaries this time"
        );
    }

    #[test]
    fn sentence_casing_on_a_function_word_after_a_cut_is_lowered() {
        assert_eq!(joined("we moved everything to", "The new office"), "we moved everything to the new office");
    }

    #[test]
    fn real_boundaries_and_names_are_left_alone() {
        let untouched = [
            ("It works.", "The next part starts here"),
            ("Did it work?", "yes it did"),
            ("Wow!", "that was fast"),
            ("Wait...", "no, go back"),
            ("I spoke to Mr.", "smith about it"),
            ("try something, e.g.", "this one"),
            ("and then", "I said no"),
            ("we flew to", "Paris on Monday"),
            ("paste the", "API key here"),
            ("I think that", "that is fine"),
        ];
        for (a, b) in untouched {
            assert_eq!(joined(a, b), format!("{a} {b}"), "{a:?} + {b:?}");
        }
    }

    // --- Joining overlapping chunks (fuzzy stitch) ---

    fn stitched(a: &str, b: &str) -> String {
        combine_chunk_results(vec![result(a, 0), result(b, 1)], &live_config())
    }

    #[test]
    fn stitch_single_word_at_seam() {
        assert_eq!(stitched("hello world", "world foo bar"), "hello world foo bar");
    }

    #[test]
    fn stitch_ignores_case_and_punctuation() {
        assert_eq!(
            stitched("I don't want to test too much, but...", "I don't want to test too much, but whatever"),
            "I don't want to test too much, but whatever"
        );
    }

    #[test]
    fn stitch_going_to_vs_gonna() {
        assert_eq!(
            stitched("Yeah, I'm going to kind of", "I'm gonna kind of pause and keep talking."),
            "Yeah, I'm going to kind of pause and keep talking."
        );
    }

    #[test]
    fn stitch_drops_cut_off_word() {
        // Real seam: the earlier chunk's last word was cut ("cable" for "cables").
        assert_eq!(
            stitched("If it all works, I might even clean up the cable.", "I might even clean up the cables. Probably not though."),
            "If it all works, I might even clean up the cables. Probably not though."
        );
    }

    #[test]
    fn stitch_drops_junk_on_both_sides() {
        // Real seam: both chunks invented words around the cut.
        assert_eq!(
            stitched(
                "a fixed address so I could stop guessing where through the day I was.",
                "I also added a voice to the address so I could stop guessing where things were."
            ),
            "a fixed address so I could stop guessing where things were."
        );
    }

    #[test]
    fn stitch_without_a_match_falls_back_to_smoothing() {
        assert_eq!(stitched("hello world", "foo bar"), "hello world foo bar");
        assert_eq!(
            stitched("left no artifacts at the chunk.", "boundaries this time"),
            "left no artifacts at the chunk boundaries this time"
        );
    }

    #[test]
    fn stitch_keeps_line_breaks_inside_chunks() {
        assert_eq!(stitched("first line\nsecond line here", "line here and more"), "first line\nsecond line here and more");
    }

    #[test]
    fn stitch_three_chunks_out_of_order() {
        let results = vec![
            result("five six seven", 2),
            result("one two three", 0),
            result("two three four five", 1),
        ];
        assert_eq!(combine_chunk_results(results, &live_config()), "one two three four five six seven");
    }
}
