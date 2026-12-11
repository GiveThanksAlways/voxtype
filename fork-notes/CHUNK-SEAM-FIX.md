# Fixing Voxtype's eager-chunking seams (pause-aware cuts + fuzzy stitch)

**For:** anyone (or their coding AI) running Voxtype with `eager_processing = true` who sees
repeated or made-up words in long dictations. The patch is
`patches/07-eager-pause-cut-fuzzy-stitch.patch` against **voxtype v1.1.0**. It touches two files,
`src/eager.rs` and `src/daemon.rs`, and adds about 170 lines (most of them tests). If your
Voxtype is a different version, use this doc as the spec and re-implement it. The logic is
small.

---

## 1. Background: why chunk at all

Whisper hears audio in fixed **30-second windows**. A short clip is padded out to 30 s, so a
5 s clip and a 28 s clip cost about the same GPU time (~250 ms on an RX 6900 XT with
large-v3-turbo). Without chunking, Voxtype waits until you release the key and then runs the
whole recording through Whisper, 30 s at a time, one after another. A 1-minute take is 2+
passes *after* you stop (0.7-2 s of waiting).

With `eager_processing = true`, `eager_chunk_secs = 28`, `eager_overlap_secs = 2`, Voxtype
transcribes 28 s chunks **while you are still talking**. When you stop, only the leftover tail
is left, which is one pass (~250 ms) no matter how long you talked.

Chunk schedule (stock): chunk *i* covers `[i*26 s, i*26 s + 28 s]`. Each chunk overlaps the next
by 2 s so a word on the boundary appears whole in at least one of them. The texts are then
joined ("stitched"), and the stitch is supposed to delete the words both chunks transcribed
from the shared 2 s.

## 2. The problem

Long dictations came back with errors at every seam (every ~26 s):

| What happened | Real example |
|---|---|
| Overlap pasted twice | "I'm going to kind of **I'm gonna kind of** pause" |
| Cut-off word + repeat | "clean up the **cable. I might even clean up the** cables" |
| Made-up words at the cut | "stop guessing where **through the day I was. I also added a voice to the address so I could stop guessing where** things were" |
| Repetition loop, real speech lost | two sentences missing, replaced by one phrase repeated 3x |

Benchmark (LibriSpeech long clips, word error rate):

| | 29 s | 1 min | 1.5 min | 3 min |
|---|---|---|---|---|
| No chunking | 4% | 6% | 4% | 3% |
| Stock chunking | 4% | 11% | 10% | 10% |

Every extra error was at a seam. Between seams the text was word-for-word identical to the
unchunked run.

## 3. Root causes

1. **Cuts land mid-word.** Stock cuts at exactly 28 s, wherever that falls. Whisper sees half a
   word at the edge of a chunk and guesses. Guessing is where the invented words and loops come
   from. This is a known long-form Whisper failure (WhisperX and WhisperAlign both describe
   it: fixed-length splits cause boundary hallucinations, repetition loops and skipped content).
2. **The stitch needs an exact match.** Stock `deduplicate_boundary` removes a duplicate only if
   the end of one chunk equals the start of the next word-for-word, including punctuation. The
   two chunks almost never transcribe the overlap identically ("but..." vs "but", "Windows" vs
   "window", "going to" vs "gonna", "cable" vs "cables"), so the duplicate stays in.

Shrinking the overlap does not help. At 1 s or 0 s the boundary word gets cut instead of
repeated (tested: same or worse error rates).

## 4. The fix

### Fix 1: cut at a pause (`chunk_ranges` in `src/eager.rs`)

Instead of ending every chunk at exactly 28 s, end it at the **quietest moment between 22 and
28 s** into the chunk. People pause to breathe every few seconds, so there is almost always a
gap, and no word gets split.

Algorithm:
- Search range for chunk starting at `start`: `[start + 22 s, start + 28 s]`
  (`CUT_SEARCH_SECS = 6.0`, measured back from `eager_chunk_secs`).
- Slide a **100 ms window** (1600 samples at 16 kHz) across that range in **10 ms hops**
  (160 samples). Energy = sum of squared samples, updated incrementally (subtract the samples
  leaving, add the samples entering), so it's O(n) per chunk.
- Cut at the **middle of the lowest-energy window**. On ties, the later one wins (keeps chunks
  long).
- Next chunk starts `overlap_secs` (2 s) before that cut.
- A chunk is only created once the audio reaches `start + 28 s`, so its cut point never
  changes as more audio arrives. Recomputing the ranges on every poll always gives the same
  answer for chunks already sent.
- New helper `tail_start(audio, chunks_sent)` = end of the last sent chunk minus the overlap
  (replaces the stock `chunks_sent * stride`).

Every chunk is still at most 28 s, so it is still one Whisper pass. Speed is unchanged.

### Fix 2: fuzzy stitch (`stitch` in `src/eager.rs`, replaces `deduplicate_boundary`)

Join chunk B onto everything so far (A) like this:
1. Take the **last 12 words of A** and the **first 12 words of B** (`STITCH_WINDOW = 12`).
2. Normalize every word: lowercase, strip all non-alphanumeric characters ("But..." → "but",
   "I'm" → "im").
3. Two words match if equal after normalizing, **or** one is a prefix of the other, at least 4
   characters long, differing by at most 2 characters ("cable"/"cables", "window"/"windows").
4. Find the **longest run of consecutive matching words** that starts in A's last 12 and in
   B's first 12. The run may extend past B's first 12 words.
5. Accept the run only if:
   - it is **at least 2 words**, or 1 word sitting exactly at the seam (end of A, start of B),
     so a chance match on "the" doesn't count;
   - at most **6 words of A come after it** (`MAX_PREV_TRAILING = 6`). Those are the cut-off
     junk at the end of chunk A.
6. Result = A up to the start of the run + B from the start of the run. That drops A's
   trailing junk, B's leading junk, and one copy of the overlap. The kept copy is **B's**,
   because there those words sat mid-chunk and were heard with full context.
7. No acceptable run → just join with a space.

How it handles the real cases:
- "I'm going to kind of" + "I'm gonna kind of pause…" → run "kind of" → "I'm going to kind of
  pause…"
- "…clean up the cable." + "I might even clean up the cables. Probably…" → run "I might even
  clean up the", trailing "cable." dropped → "…clean up the cables. Probably…"
- "…stop guessing where through the day I was." + "I also added a voice to the address so I
  could stop guessing where things were." → run "address so I could stop guessing where",
  junk dropped on both sides → "…stop guessing where things were."

### Daemon changes (`src/daemon.rs`, 2 spots)

- `process_eager_chunks`: replace `count_complete_chunks` + `extract_chunk` with
  `eager::chunk_ranges(accumulated_audio, cfg)` and send `audio[start..end]` for each range
  not yet sent.
- `finish_eager_recording`: `tail_start = eager::tail_start(&accumulated_audio, chunks_sent, cfg)`.
- `combine_chunk_results` now calls `stitch` in a loop (sorted by chunk index, as before).

Chunk transcription is unchanged: one background job per chunk, the model stays loaded, and
chunks are 26+ s apart so there's never more than one on the GPU.

## 5. Results

| | 29 s | 1 min | 1.5 min | 3 min |
|---|---|---|---|---|
| No chunking | 4% | 6% | 4% | 3% |
| Stock chunking | 4% | 11% | 10% | 10% |
| **Patched (2 s overlap)** | **4%** | **6%** | **4%** | **6%** |

No repeats or invented words at any seam. The 3-minute clip's remaining gap is ordinary
Whisper variation (name spellings, "wish"/"wished"), not seams. In live use, a 129 s technical
passage had 5 seams, all clean.

Cost:
| | Time |
|---|---|
| Key-up → text (the tail pass) | 205-280 ms, same as stock chunking |
| Finding cut points, 5 min of audio | ~1.1 ms (the daemon polls every 100 ms while recording) |
| Stitching | 0.01-0.1 ms |

## 6. Tests included in the patch

`cargo test --lib --no-default-features eager` (29 tests). New ones:
- the three real seams above, plus "but..." vs "but" (punctuation);
- no overlap, single word at the seam, empty sides;
- `chunk_ranges` with a synthetic silent gap at 24.0-24.3 s: the cut must land in the gap, the
  next chunk must start 2 s before it, and with no pause the cut must be at most 28 s in.

## 7. Build and install (Linux, AMD/Vulkan; adjust `--features` for CUDA etc.)

```sh
git clone https://github.com/peteonrails/voxtype && cd voxtype && git checkout v1.1.0
git apply 07-eager-pause-cut-fuzzy-stitch.patch
cargo test --lib --no-default-features eager
cargo build --release --features gpu-vulkan --bin voxtype

mkdir -p ~/.local/lib/voxtype-seam
cp target/release/voxtype ~/.local/lib/voxtype-seam/
ln -sf /usr/lib/voxtype/voxtype-osd ~/.local/lib/voxtype-seam/voxtype-osd   # pop-up is found next to the binary

mkdir -p ~/.config/systemd/user/voxtype.service.d
cat > ~/.config/systemd/user/voxtype.service.d/seam.conf <<'EOF'
[Service]
ExecStart=
ExecStart=%h/.local/lib/voxtype-seam/voxtype daemon
EOF
systemctl --user daemon-reload && systemctl --user restart voxtype
journalctl --user -u voxtype -n 30 | grep -E "Vulkan0|Model loaded"   # must name your GPU
```

Config stays the same: `eager_processing = true`, `eager_chunk_secs = 28.0`,
`eager_overlap_secs = 2.0`. Keep the overlap at 2 s; 1 s and 0 s tested worse.

Revert: `rm ~/.config/systemd/user/voxtype.service.d/seam.conf && systemctl --user daemon-reload && systemctl --user restart voxtype`.

## 8. Known limits

- A long run of speech with no pause at all between 22 and 28 s still gets a mid-word cut
  (at the quietest available spot). The fuzzy stitch cleans up most of those.
- Whisper can still mishear names it doesn't know (Hyprland → "Hyperland", kubectl →
  "Q-Control"). That's unrelated to chunking; add those words to `initial_prompt`.
- The 22 s lower bound is a judgment call, not a published number. 6 s of search almost always
  contains a breath.
