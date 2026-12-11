"""GPU-level profiler: per-stage and per-op breakdown from ggml's Vulkan perf logger.

    uv run profiler/vkperf.py <variant> [--clip s03]

Runs one transcription of <clip> with GGML_VK_PERF_LOGGER=1 (which timestamps every
op; it serializes the GPU so absolute numbers run a little high) and classifies each
ggml graph launch into Whisper's stages:

    conv    : IM2COL + conv stem (mel -> 1500 frames)
    encode  : 32 transformer layers over the 30 s window  <- where the time goes
    cross   : cross-attention K/V projection for the decoder
    decode  : one launch per generated token (MUL_MAT_VEC, tiny batches)

and reports achieved TFLOP/s against the RX 6900 XT's ~46 TFLOP/s FP16 peak.
"""

import argparse
import os
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from prof_asr import ROOT, STOCK_BENCH, VARIANTS  # noqa: E402

PEAK_TFLOPS = 46.08  # RX 6900 XT, packed FP16, boost clock
OP_RE = re.compile(r"^([A-Z_]+)(.*?): (\d+) x ([\d.]+) us = ([\d.]+) us(?: \(([\d.]+) GFLOPS/s\))?")


def parse(log):
    graphs, cur = [], None
    for line in log.splitlines():
        if line.startswith("Vulkan Timings"):
            cur = []
            graphs.append(cur)
        elif cur is not None and (m := OP_RE.match(line)):
            op, shape, n, per, tot, gf = m.groups()
            cur.append({"op": op, "shape": shape.strip(), "n": int(n), "us": float(tot),
                        "gflop": float(gf) * float(tot) / 1e6 if gf else 0.0})
    return graphs


def stage(ops):
    names = {o["op"] for o in ops}
    if "IM2COL" in names:
        return "conv"
    if "MUL_MAT_VEC" in names or any(o["op"].startswith("MUL_MAT_ADD") for o in ops):
        return "decode"
    if "SOFT_MAX" in names or "FLASH_ATTN_EXT" in names:
        return "encode"
    return "cross"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("variant")
    ap.add_argument("--clip", default="s03")
    a = ap.parse_args()
    v = VARIANTS[a.variant]
    cmd = [str(v.get("bench", STOCK_BENCH)), "--manifest", str(ROOT / "corpus/manifest.json"),
           "--reps", "1", "--clips", a.clip, "--whisper-toml", v["toml"]]
    env = {**os.environ, **v.get("env", {}), "GGML_VK_PERF_LOGGER": "1"}
    log = subprocess.run(cmd, capture_output=True, text=True, env=env).stderr
    out = ROOT / f"results/vkperf/{a.variant}_{a.clip}.log"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(log)

    graphs = parse(log)
    # vt-bench runs 2 warm-ups + 1 measured transcription of the same clip; keep the
    # last third (the measured one). Beam-search retries would add more; flag it.
    per_run = len(graphs) // 3
    measured = graphs[-per_run:]
    stages = defaultdict(lambda: {"us": 0.0, "launches": 0, "gflop": 0.0})
    enc_ops = defaultdict(lambda: {"us": 0.0, "gflop": 0.0})
    for g in measured:
        s = stage(g)
        stages[s]["us"] += sum(o["us"] for o in g)
        stages[s]["gflop"] += sum(o["gflop"] for o in g)
        stages[s]["launches"] += 1
        if s == "encode":
            for o in g:
                key = o["op"] + (" " + o["shape"] if o["op"].startswith(("MUL_MAT", "FLASH")) else "")
                enc_ops[key]["us"] += o["us"]
                enc_ops[key]["gflop"] += o["gflop"]

    total = sum(s["us"] for s in stages.values())
    print(f"== {a.variant} on {a.clip}: {per_run} graph launches, GPU total {total/1e3:.1f} ms ==")
    for name in ["conv", "encode", "cross", "decode"]:
        s = stages.get(name)
        if s:
            tf = s["gflop"] / s["us"] * 1e3 if s["us"] else 0
            print(f"  {name:7s} {s['us']/1e3:8.1f} ms  {s['us']/total*100:5.1f}%  "
                  f"x{s['launches']:<3d} {tf:5.1f} TFLOP/s ({tf/PEAK_TFLOPS*100:4.1f}% of peak)")
    enc = stages.get("encode")
    if enc:
        print(f"\n  encoder: {enc['gflop']/1e3:.2f} TFLOP of matmul work; at FP16 peak that is "
              f"{enc['gflop']/PEAK_TFLOPS:.1f} ms  (physics floor) vs {enc['us']/1e3:.1f} ms measured")
        print("  top encoder ops:")
        for k, d in sorted(enc_ops.items(), key=lambda kv: -kv[1]["us"])[:12]:
            tf = f"{d["gflop"]/d["us"]*1e3:5.1f} TFLOP/s" if d["gflop"] else ""
            print(f"    {d['us']/1e3:7.1f} ms  {d['us']/enc['us']*100:5.1f}%  {k:60s} {tf}")


if __name__ == "__main__":
    main()
