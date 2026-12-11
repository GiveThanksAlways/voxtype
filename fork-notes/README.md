# Fork notes: Spencer's Voxtype build (`eager-pause-cut-fuzzy-stitch-v1.3`)

This branch is **voxtype v1.3.2 with my eager-chunking approach merged into upstream's**. It also
holds the config, setup and research behind it. It is meant for people (and AI agents) who want
to reproduce the setup or learn from the experiments. It is not an upstream PR.

The original patch, exactly as it ran on v1.1.0, is archived on branch
`eager-pause-cut-fuzzy-stitch`.

**Machine:** Omarchy (Arch + Hyprland), Ryzen 7 5800X3D, Radeon RX 6900 XT (RDNA2, 16 GB), Mesa
RADV Vulkan, whisper `large-v3-turbo` q8_0.

## The merge: what comes from where

Upstream fixed the seam bug independently in v1.1.1 (`40aca5a1`, `43169a24`, `ab3b3ea0`):
disjoint chunks, each cut at the quietest 120 ms in the **last 1.5 s** before the nominal length,
plus punctuation smoothing at cuts and VAD gating of silent chunks. This branch keeps all of that
and puts back the parts of my patch I think work better:

| Piece | Source |
|---|---|
| Quiet-stretch detection (120 ms of 20 ms frames), stable boundaries | upstream |
| Cut search window: **last 6 s** before the nominal length (22-28 s for 28 s chunks), capped at half a chunk | mine (upstream: 1.5 s) |
| `eager_overlap_secs` works again (**default 0**, opt-in): each chunk starts that far before the previous cut | mine (upstream: ignored) |
| Overlapping seams joined by **fuzzy stitch** (ignores case/punctuation, cable/cables, drops cut-off junk); only used when overlap > 0 | mine |
| Seams without overlap or without a match: punctuation smoothing | upstream |
| VAD skips silent chunks, other engines, everything else | upstream |

Recommended: `eager_chunk_secs = 28`, `eager_overlap_secs = 0` (the default on this branch).

Code: `src/eager.rs` (logic + tests); `src/daemon.rs` and the eager contract test only pass the
config through; config comments and docs updated to match.

## Benchmark: did the merge make the right calls? (2026-12-10)

20 long clips: LibriSpeech m28/l60/l90/l165 (29-167 s), each with 0/5/10/15/20 s of leading silence
so the chunk cuts land on different words. 28 s chunks, q8_0 + flash attention + prompt, RX 6900 XT.
"Chunk errors" = words that differ from the same model transcribing the whole clip unchunked, so
only errors caused by chunking are counted. Full per-seam diffs: `research/results/seam13_summary.md`.

| variant | WER % | chunk-WER % | words wrong vs unchunked | key-up tail (median) |
|---|---|---|---|---|
| no chunking | 4.74 | 0 | 0 | — |
| stock v1.3.2 (1.5 s search, disjoint) | 5.86 | 2.10 | 120 | 223 ms |
| **merged, 6 s search, overlap 0** | **5.12** | **1.06** | **67** | 234 ms |
| merged, 6 s search, overlap 1 s + fuzzy stitch | 6.39 | 2.38 | 139 | 251 ms |
| merged, 6 s search, overlap 2 s + fuzzy stitch | 5.59 | 1.69 | 104 | 236 ms |
| v1.1.0 + patch 07 (the old live build: 6 s search, 2 s overlap + fuzzy stitch) | 6.44 | 2.62* | 192* | 224 ms |

- **The 6 s pause search is a clear win:** chunking errors about halved vs stock (120 → 67 words).
  Stock's 1.5 s window cut mid-word ("roast" → "rose priced and", "decorative" → "dexter's the
  record of"); the 6 s window found real pauses.
- **Overlap + fuzzy stitch didn't pay off on top of good cuts.** Its main failure was deleting a
  phrase the speaker really repeated near a seam ("where is my brother now? … where is my brother
  now", "the metal forest? where is that, the metal forest?"), exactly the risk upstream noted. Once
  cuts land in pauses, there's little cut-off junk left for the stitch to clean up. So overlap is
  off by default and the stitch stays as an opt-in.
- *The old v1.1.0 build is scored against its own unchunked run. Its Whisper wrapper also looped
  on one clip (the prompt repeated 12 times), which v1.3.2 didn't do. Without that clip: v1.1.0
  build 5.71% WER, stock v1.3.2 5.91%, merged overlap 0 5.20%. Upgrading to the merged branch
  with overlap 0 is better on both counts.
- Key-up latency is the same within noise (~225-250 ms).
- Caveats: one run per variant, read-aloud audiobook speech (natural pauses, lots of repeated
  dialogue). Fast, pause-free dictation may favour overlap more; re-test with real recordings.
- Idea not tried yet: dedupe the overlap by Whisper timestamps instead of text, which can't confuse
  a real repeat with a duplicate.

Benchmark kit: `research/bench13/` (vt-bench for v1.3, `--features merged` builds against this
branch) and `research/profiler/seam13.py`.

## What else is here

| Path | What it is |
|---|---|
| [CHUNK-SEAM-FIX.md](CHUNK-SEAM-FIX.md) | The original seam problem, root causes and my fix (written for v1.1.0) |
| [SPEEDUP-GUIDE.md](SPEEDUP-GUIDE.md) | Config-only speed-ups: q8_0, flash attention, punctuated prompt, eager 28 s/2 s, paste mode |
| [setup/config.toml](setup/config.toml) | My `~/.config/voxtype/config.toml` (replace `/home/YOU`); `config.stock.toml` is the original |
| [setup/seam.conf](setup/seam.conf) | systemd drop-in that runs the custom binary instead of `/usr/bin/voxtype` |
| [setup/hyprland-bindings.lua](setup/hyprland-bindings.lua) | Right Ctrl toggles dictation (`voxtype record toggle`) |
| [tools/vt_stats.py](tools/vt_stats.py) | Live latency report from the voxtype journal (no transcripts printed) |
| [FINDINGS.md](FINDINGS.md) | Full lab notebook (v1.1.0 era): every experiment, numbers, verdicts |
| `research/` | Benchmark harness, profilers, experimental patches, GPU kernels (**not deployed**) |

## Reproduce

```sh
git clone -b eager-pause-cut-fuzzy-stitch-v1.3 git@github.com:GiveThanksAlways/voxtype.git && cd voxtype
cargo build --release --features gpu-vulkan --bin voxtype   # needs Vulkan headers (VULKAN_SDK)
mkdir -p ~/.local/lib/voxtype-seam
cp target/release/voxtype ~/.local/lib/voxtype-seam/
ln -sf /usr/lib/voxtype/voxtype-osd ~/.local/lib/voxtype-seam/voxtype-osd   # keeps the on-screen pop-up
mkdir -p ~/.config/systemd/user/voxtype.service.d
cp fork-notes/setup/seam.conf ~/.config/systemd/user/voxtype.service.d/
systemctl --user daemon-reload && systemctl --user restart voxtype
```

This assumes the `voxtype-bin` package supplies the base unit and the OSD; keep it on the same version (1.3.2) so the OSD matches. Model:
`ggml-large-v3-turbo-q8_0.bin` from `huggingface.co/ggerganov/whisper.cpp`, path set in
`config.toml`.

**Revert:** `rm ~/.config/systemd/user/voxtype.service.d/seam.conf && systemctl --user daemon-reload && systemctl --user restart voxtype`

## Results summary (v1.1.0 patch; the v1.3 merge is not benchmarked yet)

| | key-up → text, <8 s | 8–30 s | 30–60 s | long-clip WER |
|---|---|---|---|---|
| Stock (f16, no FA) | 260 ms | 382 ms | 780 ms | 3–6% |
| + config speed-ups | 244 ms | 317 ms | 694 ms | 3–6% |
| + eager 28 s / 2 s (stock stitch) | – | ~300 ms | ~270 ms | **10–11%** (seam repeats) |
| + this patch | – | ~250 ms | ~250 ms | **4–6%** |

## `research/` (experiments, not deployed)

- `patches/01–06`: voxtype `src/transcribe/whisper.rs` experiments (state reuse, audio_ctx
  shrink, repeat guard, token cap, verify-and-fallback). Mostly "future" or "reject"; see FINDINGS.
- `patches/07`: the same change as this branch's code commit, as a plain patch.
- `patches/ggml-01…04`, `kernels/`: custom **whisper.cpp 1.8.3 / ggml Vulkan** changes (RDNA2
  flash-attention kernel, fused bias/residual adds, mmq tile). Encoder 135 → 92 ms. They patch
  whisper-rs-sys, not voxtype, so they were never in the live build.
- `bench/` (`vt-bench`), `profiler/`: the measurement harness. Paths assume the original
  `whisper-latency` layout (`third_party/voxtype` + worktrees); see `research/README.md`.
  ⚠ `build_variant.sh` runs `git reset --hard v1.1.0` on the worktree it reuses.

## Lessons and preferences

- Measure on your own driver: flash attention is ~15% faster on RADV but 2× slower on AMD's
  Windows driver. AMDVLK was ~20× slower than RADV. whisper.cpp master was slower than 1.8.3 on RDNA2.
- q8_0 vs f16: f16 is ~25% slower with the same WER. q5_0 ties q8_0. Stay on turbo q8_0.
- Avoid `context_window_optimization` (breaks turbo: repeats/truncation), `streaming`, small
  models, and LLM post-processing (it eats the latency win).
- Word hints in `initial_prompt` don't slow dictation; past ~200 words the extras are ignored.
  Rely on Whisper for punctuation rather than adding post-processing.
