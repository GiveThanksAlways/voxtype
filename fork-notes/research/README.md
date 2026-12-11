# whisper-latency

Profiling and speeding up voxtype (Omarchy's push-to-talk dictation) on this box:
Ryzen 7 5800X3D + RX 6900 XT (RDNA2, RADV Vulkan), whisper large-v3-turbo.

Every change gets measured on its own against the same corpus before anything is combined.

## Layout

- `bench/` — `vt-bench`, a Rust harness that links voxtype 1.1.0's own `WhisperTranscriber`
  (same code path as the daemon), loads the model once, and times each transcription.
- `profiler/build_corpus.py` — builds fixed 2 s … 167 s clips (LibriSpeech) with reference text.
- `profiler/prof_asr.py` — runs variants through vt-bench, scores median latency + WER,
  writes `results/asr/*.jsonl` and `results/asr_summary.md`.
- `patches/` — code changes to voxtype / whisper.cpp, one experiment per patch.
- `FINDINGS.md` — the running lab notebook.

## Setup

```sh
mise install                                  # cmake, rust, uv (project-local)
git clone https://github.com/peteonrails/voxtype third_party/voxtype && git -C third_party/voxtype checkout v1.1.0
git clone --depth 1 https://github.com/KhronosGroup/Vulkan-Headers third_party/Vulkan-Headers
mkdir -p third_party/vksdk/lib && ln -s ../Vulkan-Headers/include third_party/vksdk/include \
  && ln -s /usr/lib/libvulkan.so third_party/vksdk/lib/
(cd bench && VULKAN_SDK=$PWD/../third_party/vksdk cargo build --release)
uv run profiler/build_corpus.py
uv run profiler/prof_asr.py baseline q8 flash
```
