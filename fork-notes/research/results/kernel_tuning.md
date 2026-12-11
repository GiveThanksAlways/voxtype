# ggml Vulkan kernel tuning on RX 6900 XT (RDNA2), live config (q8_0 turbo + flash attention)

Standalone whisper.cpp v1.8.3 (identical ggml to voxtype's bundled copy), `whisper-bench` encoder pass.
Patch: `patches/ggml-01-tuning-knobs.patch` (env overrides, no behavior change when unset).

Baseline encoder: **135 ms**. Op split: FLASH_ATTN_EXT 44.7 ms, q8 MUL_MATs ~70 ms (21–24 TFLOP/s),
ADD 15.6 ms, rest small.

## Scalar flash attention tiles (`kernels/fa_sweep.sh`)

    Br Bc Dsplit WG     FA ms   encode ms
    default (8 32 8 128) 44.8   135.0
    8 64 8 128           46.2   129.4
    4 32 8 128           50.2   132.8
    8 32 4 128           63.0   144.6
    16 32 8 128          94.0   176.4
    8 64 8 256           65.3   146.2
    16 32 4 128         714.3   782.1   (register spill)

Default is at/near the optimum; differences ≤ noise (perf-logger samples vary ~±10%).
The kernel computes in FP32 (vec4) regardless of f16acc and reduces each Q·K dot across 8 lanes
with subgroup shuffles → design-limited, not tile-limited.

## q8 matmul tile size

AMD without coopmat (RDNA2) disables the 128×128 "large" tile. Forcing it on (`VK_MM_LARGE=1`):
encode 135.8 → 185.8 ms; matmuls 21–24 → 13–16 TFLOP/s. Upstream default is correct.

## tinygrad (for comparison)

`tinygrad_bench/encoder_bench.py`, same encoder shape, random FP16 weights, DEV=CL (ROCm OpenCL):
1301 ms untuned (6.5–9.6× slower). AMD backend refuses gfx1030. BEAM=2 stopped after ~7 min.

## Custom kernel: `kernels/fa_rdna2.comp` (patch `ggml-02-fa-rdna2-kernel.patch`, includes ggml-01 knobs)

Tiled flash attention for Whisper's encoder shape (N=1500, D=64, F16 K/V, no mask):
64x64 tiles per workgroup (256 threads), Q/K/V^T/P staged in LDS, 4x4 register micro-tiles,
packed f16vec2 FMAs folded into FP32 every 16 products, online softmax via 16-lane shuffles.
Enabled automatically for matching shapes; `VK_FA_RDNA2=0` falls back to the stock kernel.

    q8 turbo + FA, whisper-bench    FLASH_ATTN_EXT (encoder)   encode
    stock scalar kernel             44.2 ms                    134.3 ms
    fa_rdna2                        20.4 ms (2.2x)             111.2 ms (-17%)

Transcripts identical on s05, m20, m28 (whisper-cli).

## Fused bias/residual adds in the q8 matmul epilogue (patch `ggml-03-fa-rdna2-plus-fused-add.patch`)

ggml only fused MUL_MAT+ADD(+ADD) for mat-vec (decode). Added a FUSE_ADD variant of `mul_mmq.comp`
(q8_0 x q8_1) whose store epilogue adds a row bias and/or a full residual, plus graph-fusion
rules for batched q8_0 matmuls. `VK_MM_FADD=0` disables. Dispatch asserts if a fused node
would land on a path that can't apply the adds.

    q8 turbo + FA + fa_rdna2, whisper-bench   encode
    no fusion                                  112.3 ms
    fused adds                                 100.9 ms (-10%)

Transcripts identical on s05, m20, m28.
Encoder total vs stock live config: 135 -> 101 ms (-25%).
