# Fork notes: Spencer's Voxtype build (`eager-pause-cut-fuzzy-stitch`)

This branch is **voxtype v1.1.0 plus one patch**, exactly the build that runs on my desktop. It also
holds the config, setup and research behind it. It is meant for people (and AI agents) who want
to reproduce the setup or learn from the experiments. It is not an upstream PR.

**Machine:** Omarchy (Arch + Hyprland), Ryzen 7 5800X3D, Radeon RX 6900 XT (RDNA2, 16 GB), Mesa
RADV Vulkan, whisper `large-v3-turbo` q8_0.

## What's on this branch

| Commit / path | What it is | Status |
|---|---|---|
| `src/eager.rs`, `src/daemon.rs` (first commit) | Pause-aware eager chunk cuts + fuzzy seam stitch. See [CHUNK-SEAM-FIX.md](CHUNK-SEAM-FIX.md) | **Running live** |
| [SPEEDUP-GUIDE.md](SPEEDUP-GUIDE.md) | Config-only speed-ups: q8_0, flash attention, punctuated prompt, eager 28 s/2 s, paste mode | **Live** |
| [setup/config.toml](setup/config.toml) | My `~/.config/voxtype/config.toml` (replace `/home/YOU`); `config.stock.toml` is the original for diffing | Live |
| [setup/seam.conf](setup/seam.conf) | systemd drop-in that runs the patched binary instead of `/usr/bin/voxtype` | Live |
| [setup/hyprland-bindings.lua](setup/hyprland-bindings.lua) | Right Ctrl toggles dictation (`voxtype record toggle`) | Live |
| [tools/vt_stats.py](tools/vt_stats.py) | Live latency report from the voxtype journal (no transcripts printed) | Tool |
| [FINDINGS.md](FINDINGS.md) | Full lab notebook: every experiment, numbers, verdicts | Reference |
| `research/` | Benchmark harness, profilers, experimental patches, GPU kernels | **Experiments, NOT deployed** |

## Upstream status (checked 2026-12-10)

Upstream fixed the same seam bug independently in **v1.1.1** (commits `40aca5a1`, `43169a24`,
`ab3b3ea0`). Its chunks don't overlap; each is cut at the quietest 20 ms frame in the last 1.5 s,
so there's nothing to deduplicate. My patch instead keeps a 2 s overlap, cuts at the quietest
100 ms between 22 and 28 s, and fuzzy-stitches the overlap. If you're on v1.1.1 or newer, try stock
first. This patch is a record of what ran on v1.1.0. A head-to-head benchmark against upstream
hasn't been done yet.

## Reproduce

```sh
git clone -b eager-pause-cut-fuzzy-stitch git@github.com:GiveThanksAlways/voxtype.git && cd voxtype
cargo build --release --features gpu-vulkan --bin voxtype
mkdir -p ~/.local/lib/voxtype-seam
cp target/release/voxtype ~/.local/lib/voxtype-seam/
ln -sf /usr/lib/voxtype/voxtype-osd ~/.local/lib/voxtype-seam/voxtype-osd   # keeps the on-screen pop-up
mkdir -p ~/.config/systemd/user/voxtype.service.d
cp fork-notes/setup/seam.conf ~/.config/systemd/user/voxtype.service.d/
systemctl --user daemon-reload && systemctl --user restart voxtype
```

This assumes the `voxtype-bin` package (1.1.0) supplies the base unit and the OSD. Model:
`ggml-large-v3-turbo-q8_0.bin` from `huggingface.co/ggerganov/whisper.cpp`, path set in
`config.toml`.

**Revert:** `rm ~/.config/systemd/user/voxtype.service.d/seam.conf && systemctl --user daemon-reload && systemctl --user restart voxtype`

## Results summary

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
