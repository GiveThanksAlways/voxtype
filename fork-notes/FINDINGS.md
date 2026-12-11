# Findings

Box: Ryzen 7 5800X3D, RX 6900 XT (RDNA2, RADV Vulkan), voxtype 1.1.0 (whisper.cpp 1.8.3), model
whisper **large-v3-turbo**. Every experiment changes one thing vs `baseline` (live config: f16
turbo, no flash attention). Latency = median ms in `vt-bench` (voxtype's own transcribe path, model
preloaded); WER on LibriSpeech clips. Run-to-run drift ≈ 1%.

Raw data: `results/asr_summary.md` (12 clips, 2–167 s) and `results/asr_utts_summary.md`
(73 single utterances, robustness).

## TL;DR — recommendation (config only, no patched binary)

```toml
[whisper]
model = "~/.local/share/voxtype/models/ggml-large-v3-turbo-q8_0.bin"  # was f16
flash_attention = true
initial_prompt = "Hello, this is a dictation. It uses proper punctuation and capitalization."

[output]
pre_type_delay_ms = 20             # 0 means "use hard-coded 100 ms"
```

| | short <8 s | mid 8–30 s | long >30 s | WER (73 utts) | cased |
|---|---|---|---|---|---|
| baseline (today) | 265 ms | 357 ms | 1559 ms | 7.0% | 46/73 |
| **recommended** | **180 ms (−32%)** | **251 ms (−30%)** | **1125 ms (−28%)** | **6.0%** | **72/73** |

Plus ~80 ms earlier text appearance from the paste delay. End-to-end for a typical short
dictation: ~265 + 130 ≈ **395 ms → ~180 + 50 ≈ 230 ms** from key release to text on screen,
which is in the 200–300 ms range you see on Windows.

## Individual experiments

| change | short | mid | long | accuracy | needs patch? | verdict |
|---|---|---|---|---|---|---|
| q8_0 weights | −18% | −16% | −3% | same | no | **take** |
| q5_0 weights | −16% | −17% | −17% | same | no | skip (no gain over q8) |
| flash attention | −15% | −11% | ±0 | same | no | **take** |
| punctuated `initial_prompt` | ±0 | ±0 | ±0 | WER 7.0→6.0%, fixes lowercase bug | no | **take** |
| `pre_type_delay_ms = 20` | — | — | — | wl-copy is ready in ~1 ms (30/30) | no | **take** (−80 ms visible) |
| `context_window_optimization` (stock) | −56% | −23% | — | **broken**: 45.6% WER, repeats/truncates | no | **reject** |
| reuse whisper_state (patch 02) | −6% | −2% | −1% | same | yes | future |
| skip unused state (patch 01) | ±0 | ±0 | ±0 | same | yes | no value |
| shrink + token cap + loop-check fallback (patches 03/05/06) | −62% | — | — | 6.5% WER, ok | yes | future, **only without flash attention** |
| all of the above together | — | — | — | **broken** (55.8% WER): audio_ctx shrink + flash attention don't mix | yes | reject |

### The 30 s window ("every clip pays for 30 s")
Whisper was trained on audio padded to 30 s. Shrinking `audio_ctx` saves real compute (a 2 s clip
is ~93% padding) but the decoder then tends to loop past the end of speech: repeated phrases,
whole-sentence echoes, and truncation. Best practice is to keep the full window unless the model
was fine-tuned for dynamic context. My verify-and-fallback patch makes it safe on this corpus
(q8 + shrink, no flash: 88 ms median, 6.5% WER), but it needs a patched voxtype and must not be
combined with flash attention. → future improvement.

### Bug found: long dictations lose capitalization/punctuation
Clips over 30 s sometimes come back all lowercase with no punctuation (seen in real journal logs).
Whisper drifts into an unpunctuated style when nothing in the context shows it otherwise. The
punctuated `initial_prompt` fixes it (cased 46/73 → 72/73, 12/12 on long clips) at zero cost.
You can add vocabulary to that prompt too (e.g. "Omarchy, Hyprland, tinygrad") — it was heard as
"Amarchi".

## Where the time goes (GPU profiler, `profiler/vkperf.py`)

2 s clip, f16 baseline:

    encode  ~200 ms  91%   11 TFLOP/s (24% of the 6900 XT's 46 TFLOP/s FP16 peak)
    cross     ~5 ms   2%
    decode   ~15 ms   7%   ~1.1 ms/token, launch/bandwidth bound

- The encoder does 2.25 TFLOP per call → physics floor ≈ 49 ms. We are ~4× off.
- Big matmuls run at 16–20 TFLOP/s; attention matmuls at 6–10.
- ~43 ms is memory-bound glue: 290 unfused ADDs, SOFT_MAX, CPYs.
- The mel spectrogram / FFT is a few ms on CPU — **not** a bottleneck.

## Paste stage

`transcribed → "Text pasted"` is ~340 ms in the journal, but text appears after ~130 ms:
read clipboard → wl-copy → **100 ms hard-coded sleep** → wtype Shift+Insert → **200 ms sleep** →
restore old clipboard. Only the first sleep is visible; the second protects the restore and
should stay.

## Future improvements (need code / binary changes)

1. Upstream to voxtype: reuse `whisper_state`; a safer `context_window_optimization`
   (loop-check fallback, token cap, disable it when flash attention is on).
2. Newer whisper.cpp/ggml Vulkan backend (1.8.3 is what whisper-rs 0.16 bundles).
3. The fun one — custom kernels: the encoder is at 24% of peak. Targets in order of payoff:
   fuse bias-ADD/GELU/softmax glue (~43 ms), better attention matmul tiling for RDNA2
   (6–10 TFLOP/s today), and int8 dot-product (`dot4`) matmul for q8 weights.
   A GPU FFT/mel kernel is a nice learning exercise but saves only a few ms.
4. Eager processing (`eager_processing = true`): transcribes 30 s chunks while you are still
   talking, so long dictations finish shortly after you stop. Config-only, but chunk seams
   can hurt accuracy; untested here.

## Round 2: why Windows still feels faster, and custom GPU kernels (2026-10-04)

### Other bottleneck checks
| suspect | test | result |
|---|---|---|
| GPU idle clocks (500 MHz idle) | vt-bench with 3 s idle gaps | no effect (172 vs 174 ms) |
| newer whisper.cpp (master 2026-10-02) | whisper-bench, same model | **slower** on RDNA2: encode 150 vs 135 ms, decode 1.19 vs 0.88 ms/token. Stay on 1.8.3 |
| AMD's own driver (AMDVLK 2025.Q2.1, run locally via VK_ICD_FILENAMES) | whisper-bench | 21x slower encode (2850 ms). RADV is the right driver |
| beam-search retry on near-silent clips | journal | explains a 1.1 s clip taking 530 ms; rare |
| whisper temperature fallback on real mic audio | needs real voice recordings | **open**: likely explains real dictations running ~100 ms over bench; not exposed in voxtype config |

### Custom kernels (ggml Vulkan, whisper.cpp 1.8.3; patches/ggml-0[1-4]*.patch)
1. `kernels/fa_rdna2.comp` - new flash-attention kernel for Whisper's encoder shape:
   64x64 tiles, LDS-staged Q/K/V^T/P, 4x4 register micro-tiles, packed f16vec2 FMAs folded
   into FP32, shuffle-based online softmax. Encoder attention 44.2 -> 20.4 ms (2.2x).
2. Fused bias/residual ADDs into the q8 `mul_mmq` store epilogue (ggml only fused these for
   mat-vec). Encode 112 -> 101 ms.
3. RDNA2 medium int-dot mmq tile {256,64,64,32,16,32,1,2,2,1,32} (found by sweep). Encode 99 -> 92 ms.
   Tile-size tuning of the stock FA kernel and enabling large mmq tiles did not help.

Encoder (whisper-bench, q8 + FA): **135 -> 92 ms (-32%)**.

End to end through voxtype's own transcribe path (vt-bench, 73-utterance WER set):

| | short | mid | long | WER | cased |
|---|---|---|---|---|---|
| original baseline | 265 | 357 | 1559 | 7.0% | 46/73 |
| live config (config-only) | 180 | 251 | 1125 | 6.0% | 72/73 |
| + all three kernel changes | **~140** | **~225** | **~975** | 6.0% (identical failures) | 72/73 |

Run-to-run drift between sessions is about +-8%; compare variants within one session.
These kernel changes only reach live dictation through a patched voxtype build (not deployed).

## Round 3: eager chunking, 28 s windows (2026-10-07)

Copied from simpleWhisper on Windows (same PC): while you talk, transcribe 28 s windows with
2 s overlap, so key-up only waits for the tail. Config-only, no patched binary:

```toml
[audio]
max_duration_secs = 900
[whisper]
eager_processing = true
eager_chunk_secs = 28.0   # default 5: every chunk still pays the full 30 s encoder
eager_overlap_secs = 2.0
threads = 8
```

Kept q8_0 + flash attention. The Windows notes say FA doubled encode time, but that was on
AMD's Windows Vulkan driver; on RADV FA is 11-15% faster (round 1). Different driver,
different kernels, so quant/FA results don't transfer between the two OSes.

Live dictation, key-up -> text ready (`profiler/vt_stats.py`, reads the voxtype journal):

| config | <8 s | 8-30 s | 30-60 s | >60 s |
|---|---|---|---|---|
| f16 turbo (Sep 29 - Oct 4) | 260 | 382 | 780 | 1969 |
| q8 + FA (Oct 4 - 7) | 244 | 317 | 694 | 1255 |
| q8 + FA + eager 28/2 | - | 297 | **284** | (expect ~300) |

Known issue: chunk seam stitching. voxtype's `deduplicate_boundary` (src/eager.rs) needs an
exact word match, so "but..." vs "but" or "Windows" vs "window" fails and the 2 s overlap is
pasted twice. Seen in 2/2 early long takes. Needs a patch to fix (normalize punctuation/case,
fuzzy-align the last ~12 words).

### Accuracy check of eager chunking (vt-bench `VT_EAGER=1`, daemon-identical chunk/tail/stitch)

WER % on the long LibriSpeech clips, live config, eager on vs off:

| | m28 (29 s) | l60 | l90 | l165 |
|---|---|---|---|---|
| no chunking | 4 | 6 | 4 | 3 |
| eager 28 s / 2 s overlap (live) | 4 | 11 | 10 | 10 |
| eager 28 s / 1 s overlap | 15 | 13 | 7 | 9 |
| eager 28 s / 0 s overlap | 9 | 11 | 7 | 8 |

Every extra error with 2 s overlap is the overlap pasted twice at a seam
("…whether Sir Frederick Layton's work is real or not Sir Frederick…"); text between seams is
word-for-word identical to the unchunked run. Live dictation shows the same thing at 4/4 seams.
Shrinking the overlap doesn't fix it (words get cut instead). Fix = better stitch in
src/eager.rs (strip punctuation, fuzzy-align last ~12 words) → needs a custom voxtype build.

### q5_0 vs q8_0 rerun with the live config (2026-10-07)
Short/mid clips identical (179 vs 181 ms, 258 vs 254 ms), 73-utt WER 6.0% (q8) vs 5.8% (q5),
same failing clips. q5 was slower on l90 (1385 vs 1083 ms). Tie; stay on q8. q5 only saves VRAM.

## Round 4: pause-aware chunk cuts + fuzzy stitch (patches/07, DEPLOYED 2026-10-07)

Fixed-time 28 s cuts split words; Whisper then repeats the overlap, invents words around the
cut, or loops (known long-form failure modes: WhisperX, WhisperAlign). Two fixes in src/eager.rs:

1. **Cut at a pause:** each chunk ends at the quietest 100 ms between 22 and 28 s
   (`chunk_ranges`, sliding RMS). Still one Whisper pass per chunk.
2. **Fuzzy stitch:** longest run of matching words in the last/first 12 words of a seam,
   ignoring case/punctuation, with a short-suffix match (cable/cables). Drops cut-off junk on
   both sides (up to 6 trailing words of the earlier chunk) and keeps the later chunk's copy.

WER % on long LibriSpeech clips (same session):

| | m28 | l60 | l90 | l165 |
|---|---|---|---|---|
| no chunking | 4 | 6 | 4 | 3 |
| stock eager 28/2 | 4 | 11 | 10 | 10 |
| **patch 07, 2 s overlap** | **4** | **6** | **4** | **6** |
| patch 07, 1 s overlap | 4 | 6 | 4 | 8 |
| patch 07, 0 s overlap | 4 | 6 | 7 | 9 |

No seam repeats or invented words left. Remaining l165 diffs are ordinary Whisper variation
(name spellings, "wish"/"wished") and quote marks the scorer counts as words.

Cost: key-up tail 205-267 ms (stock eager 186-267); stitch 13-112 µs; `chunk_ranges` 1.1 ms
on 5 min of audio (daemon polls every 100 ms while recording; one call at key-up).

Deployed: `~/.local/lib/voxtype-seam/voxtype` (built from third_party/wt/seam with
`--features gpu-vulkan`), started by systemd drop-in `config/voxtype.service.d-seam.conf`
installed at `~/.config/systemd/user/voxtype.service.d/seam.conf`.
Revert: `rm ~/.config/systemd/user/voxtype.service.d/seam.conf && systemctl --user daemon-reload && systemctl --user restart voxtype`.
Local builds report `int dot: 1` (packaged binary: 0), so live speed of the patched daemon may
differ slightly from the packaged one; `vt-stats` labels its takes `[seam patch]`.

### q8_0 vs f16 (unquantized), live config minus eager (2026-10-10)

| weights | short <8s | mid 8-30s | long >30s | WER short/mid/long | 73-utt median / WER | load |
|---|---|---|---|---|---|---|
| q8_0 (live) | 175 ms | 257 ms | 1079 ms | 4.0 / 3.5 / 4.4 | 180 ms / 6.0% | 303 ms |
| f16 | 222 ms | 316 ms | 1321 ms | 4.0 / 3.5 / 4.9 | 226 ms / 6.0% | 993 ms |

f16 is ~25% slower everywhere with no accuracy gain (same 6 hard utterances fail on both).
Keep q8_0.
