# Making Voxtype fast (whisper large-v3-turbo on an AMD GPU)

**My setup:** Omarchy (Arch + Hyprland), Ryzen 7 5800X3D, Radeon RX 6900 XT (16 GB), Mesa RADV Vulkan driver, voxtype 1.1.0 (`voxtype-bin` package, Vulkan build). No patched binaries. Every change below is a config edit.

**Result,** median time from key-up to text ready, measured on my real dictations:

| Setup | Under 8 s | 8–30 s | 30–60 s | Over 60 s |
|---|---|---|---|---|
| Stock large-v3-turbo (f16) | 260 ms | 382 ms | 780 ms | ~2.0 s |
| + q8_0 model, flash attention | 244 ms | 317 ms | 694 ms | ~1.3 s |
| + eager chunking 28 s / 2 s | — | ~300 ms | ~270 ms | not measured yet |

A 57-second take now pastes in about 230 ms.

## The changes, in `~/.config/voxtype/config.toml`

```toml
[audio]
max_duration_secs = 900          # default 60 cuts off long takes

[whisper]
# q8_0 quant instead of the 1.6 GB f16 file that "large-v3-turbo" resolves to.
# Download: https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin
model = "/home/YOU/.local/share/voxtype/models/ggml-large-v3-turbo-q8_0.bin"
language = "en"                  # not "auto": skips language detection
threads = 8
flash_attention = true           # faster on RADV; MEASURE on your GPU/driver (see below)
on_demand_loading = false        # keep the model in VRAM; true reloads it on every take
gpu_isolation = false            # true spawns a subprocess per take
context_window_optimization = false   # breaks accuracy on turbo (repeats/truncation)
# A punctuated prompt fixes long takes coming back all lowercase. Add your jargon here.
initial_prompt = "Hello, this is a dictation. It uses proper punctuation and capitalization."

# The big one for long dictation: transcribe 28 s chunks WHILE you talk,
# so key-up only waits for the leftover tail.
eager_processing = true
eager_chunk_secs = 28.0          # default 5.0 is the wrong shape: each 5 s chunk still
eager_overlap_secs = 2.0         # pays for Whisper's full 30 s encoder window

[output]
mode = "paste"                   # one paste instead of typing thousands of keystrokes
paste_keys = "shift+insert"      # works in terminals too
pre_type_delay_ms = 5            # 0 means a hard-coded 100 ms; clipboard is ready in ~1 ms here
fallback_to_clipboard = true

# leave [output.post_process] unset; an LLM cleanup pass eats the whole win
```

Restart afterwards: `systemctl --user restart voxtype`.

## Things to check on your own machine

1. **Make sure it's actually on the GPU.** `journalctl --user -u voxtype | grep -i vulkan` should name your card and say `Vulkan0`. On a laptop, device 0 may be the integrated GPU; set `gpu_device`. On AMD, use RADV, not AMDVLK (AMDVLK was about 20× slower for me).
2. **Flash attention and the quant level depend on the driver.** On this same PC under Windows (AMD's own driver), flash attention made encoding **2× slower**. On Linux with RADV it's about 15% **faster**. q5_0 and q8_0 were about equal here. Try each setting both ways and keep what's faster on your setup.
3. **Measure, don't guess.** Voxtype logs every take. Compare `Recording stopped` with `Transcribed:` in `journalctl --user -u voxtype`.

## Fixing the chunk seams (optional patch)

Stock eager chunking cuts at exactly 28 s, often mid-word. Whisper then repeats the overlap,
invents a few words, or occasionally loops. On long clips that raised word errors from 3-6% to
10-11%. `patches/07-eager-pause-cut-fuzzy-stitch.patch` (against voxtype v1.1.0, two files):

1. ends each chunk at the quietest 100 ms between 22 and 28 s, so words aren't split;
2. stitches seams with fuzzy word matching (ignores case/punctuation, "cable"/"cables",
   drops cut-off junk words).

Result: long-clip errors back to 4-6%, same ~250 ms key-up time, under 1 ms extra CPU.
Build: `git checkout v1.1.0 && git apply 07-eager-pause-cut-fuzzy-stitch.patch &&
cargo build --release --features gpu-vulkan --bin voxtype`, then point the systemd unit's
`ExecStart` at the new binary (symlink `voxtype-osd` next to it so the pop-up still works).

## Don't bother with

Smaller models (base.en is fast but bad at jargon), `streaming = true` (re-transcribes a growing buffer), shrinking `audio_ctx`, beam search, or ROCm/MIGraphX/Parakeet on RDNA2 cards.
