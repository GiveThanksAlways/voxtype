"""ASR-stage profiler: run vt-bench variants over the corpus, score latency + WER.

    uv run profiler/prof_asr.py baseline q8 flash          # run named variants
    uv run profiler/prof_asr.py --list                      # show variants
    uv run profiler/prof_asr.py --report                    # rebuild results/asr_summary.md

Raw runs go to results/asr/<variant>.jsonl; the summary table compares every
variant against `baseline` (the current live config: f16 large-v3-turbo).
"""

import argparse
import json
import os
import re
import statistics
import subprocess
import sys
from pathlib import Path

import jiwer

ROOT = Path(__file__).resolve().parent.parent
MODELS = Path.home() / ".local/share/voxtype/models"
STOCK_BENCH = ROOT / "bench/target/release/vt-bench"
RESULTS = ROOT / "results/asr"
MANIFESTS = {"main": "corpus/manifest.json", "utts": "corpus/manifest_utts.json"}

F16 = MODELS / "ggml-large-v3-turbo.bin"
Q8 = MODELS / "ggml-large-v3-turbo-q8_0.bin"
Q5 = MODELS / "ggml-large-v3-turbo-q5_0.bin"


PROMPT = "Hello, this is a dictation. It uses proper punctuation and capitalization."


def wt(model, **kw):
    """Build the [whisper] TOML body for vt-bench."""
    lines = [f'model = "{model}"', 'language = "en"']
    for k, v in kw.items():
        lines.append(f"{k} = {json.dumps(v)}")
    return "\n".join(lines)


# name -> dict(toml=..., bench=optional path to a patched vt-bench build, env=optional)
VARIANTS = {
    "baseline":   {"toml": wt(F16), "note": "live config: f16 turbo, no FA"},
    "q8":         {"toml": wt(Q8), "note": "q8_0 weights"},
    "q5":         {"toml": wt(Q5), "note": "q5_0 weights"},
    "flash":      {"toml": wt(F16, flash_attention=True), "note": "flash attention"},
    "ctxopt":     {"toml": wt(F16, context_window_optimization=True),
                   "note": "audio_ctx shrink for clips <=22.5s"},
    "p01-nostate": {"toml": wt(F16), "bench": ROOT / "build/p01/vt-bench",
                    "note": "patch: skip unused whisper_state alloc"},
    "p02-reuse":   {"toml": wt(F16), "bench": ROOT / "build/p02/vt-bench",
                    "note": "patch: cache whisper_state across calls"},
    "baseline2":   {"toml": wt(F16), "note": "baseline rerun (drift check)"},
    "prompt":     {"toml": wt(F16, initial_prompt=PROMPT),
                   "note": "punctuated initial_prompt (long-clip casing fix)"},
    **{f"ctx-{mn}-{pd}": {"toml": wt(F16, context_window_optimization=True),
                         "bench": ROOT / "build/p03/vt-bench",
                         "env": {"VT_CTX_MIN": str(mn), "VT_CTX_PAD": str(pd), "VT_CTX_MAXDUR": "28"},
                         "note": f"reuse + audio_ctx floor {mn} ({mn/50:.0f}s) pad {pd} ({pd/50:.1f}s)"}
       for mn, pd in [(384, 128), (512, 256), (768, 256), (1024, 256), (1024, 384)]},
    **{f"ctxg-{mn}-{pd}": {"toml": wt(F16, context_window_optimization=True, initial_prompt=PROMPT),
                          "bench": ROOT / "build/p04/vt-bench",
                          "env": {"VT_CTX_MIN": str(mn), "VT_CTX_PAD": str(pd), "VT_CTX_MAXDUR": "28"},
                          "note": f"reuse + prompt + repeat-guard + audio_ctx floor {mn} pad {pd}"}
       for mn, pd in [(384, 128), (384, 256), (512, 256), (768, 256)]},
    **{f"ctxc-{mn}-{pd}": {"toml": wt(F16, context_window_optimization=True, initial_prompt=PROMPT),
                          "bench": ROOT / "build/p05/vt-bench",
                          "env": {"VT_CTX_MIN": str(mn), "VT_CTX_PAD": str(pd), "VT_CTX_MAXDUR": "28"},
                          "note": f"ctxg + max_tokens cap (10 tok/s), floor {mn} pad {pd}"}
       for mn, pd in [(384, 128), (512, 256), (768, 256)]},
    "ctxv": {"toml": wt(F16, context_window_optimization=True, initial_prompt=PROMPT),
             "bench": ROOT / "build/p06/vt-bench", "env": {"VT_CTX_MAXDUR": "28"},
             "note": "reuse + prompt + stock audio_ctx shrink (to 28s) + token cap + loop-check fallback"},
    "combo-config": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT),
                     "note": "CONFIG ONLY: q8 + flash + prompt"},
    "combo-all": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, context_window_optimization=True),
                  "bench": ROOT / "build/p06/vt-bench", "env": {"VT_CTX_MAXDUR": "28"},
                  "note": "q8 + flash + prompt + reuse + shrink/verify/fallback (patched)"},
    "combo-noflash": {"toml": wt(Q8, initial_prompt=PROMPT, context_window_optimization=True),
                      "bench": ROOT / "build/p06/vt-bench", "env": {"VT_CTX_MAXDUR": "28"},
                      "note": "q8 + prompt + reuse + shrink/verify/fallback, NO flash"},
    "combo-fa": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT),
                 "bench": ROOT / "build/fa/vt-bench",
                 "note": "live config + custom RDNA2 flash-attn kernel"},
    "combo-fa-off": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT),
                     "bench": ROOT / "build/fa/vt-bench", "env": {"VK_FA_RDNA2": "0"},
                     "note": "same build, custom kernel disabled (control)"},
    "combo-k2": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT),
                 "bench": ROOT / "build/k2/vt-bench",
                 "note": "live config + fa_rdna2 kernel + fused matmul adds"},
    "combo-k3": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT),
                 "bench": ROOT / "build/k3/vt-bench",
                 "note": "live config + fa_rdna2 + fused adds + RDNA2 mmq tile"},
    "live":       {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8),
                   "note": "live config 2026-10-07 minus eager"},
    "live-eager": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8,
                              eager_chunk_secs=28.0, eager_overlap_secs=2.0),
                   "env": {"VT_EAGER": "1"},
                   "note": "live config 2026-10-07: eager 28 s / 2 s chunks + stitch"},
    "live-eager-ov0.0": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8,
                              eager_chunk_secs=28.0, eager_overlap_secs=0.0),
                   "env": {"VT_EAGER": "1"}, "note": "eager 28 s, 0.0 s overlap"},
    "live-eager-ov1.0": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8,
                              eager_chunk_secs=28.0, eager_overlap_secs=1.0),
                   "env": {"VT_EAGER": "1"}, "note": "eager 28 s, 1.0 s overlap"},
    "live-q5":    {"toml": wt(Q5, flash_attention=True, initial_prompt=PROMPT, threads=8),
                   "note": "live config minus eager, q5_0 weights"},
    "live-f16":   {"toml": wt(F16, flash_attention=True, initial_prompt=PROMPT, threads=8),
                   "note": "live config minus eager, f16 weights (no quantization)"},
    "seam-ov2.0": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8,
                              eager_chunk_secs=28.0, eager_overlap_secs=2.0),
                   "bench": ROOT / "build/seam/vt-bench", "env": {"VT_EAGER": "1"},
                   "note": "patch 07: pause-aware cut (22-28 s) + fuzzy stitch, 2.0 s overlap"},
    "seam-ov1.0": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8,
                              eager_chunk_secs=28.0, eager_overlap_secs=1.0),
                   "bench": ROOT / "build/seam/vt-bench", "env": {"VT_EAGER": "1"},
                   "note": "patch 07: pause-aware cut (22-28 s) + fuzzy stitch, 1.0 s overlap"},
    "seam-ov0.0": {"toml": wt(Q8, flash_attention=True, initial_prompt=PROMPT, threads=8,
                              eager_chunk_secs=28.0, eager_overlap_secs=0.0),
                   "bench": ROOT / "build/seam/vt-bench", "env": {"VT_EAGER": "1"},
                   "note": "patch 07: pause-aware cut (22-28 s) + fuzzy stitch, 0.0 s overlap"},
    "base.en":    {"toml": wt(MODELS / "ggml-base.en.bin"), "note": "tiny model, reference point"},
}


def normalize(s):
    s = s.lower().replace("-", " ")
    s = re.sub(r"[^a-z0-9' ]+", " ", s)
    return " ".join(s.split())


def run_variant(name, reps, clips, corpus="main"):
    v = VARIANTS[name]
    bench = v.get("bench", STOCK_BENCH)
    cmd = [str(bench), "--manifest", str(ROOT / MANIFESTS[corpus]),
           "--reps", str(reps), "--whisper-toml", v["toml"]]
    if clips:
        cmd += ["--clips", clips]
    env = {**os.environ, **v.get("env", {})}
    print(f"[{name}] {v['note']}", file=sys.stderr)
    out = subprocess.run(cmd, capture_output=True, text=True, env=env, check=True).stdout
    rdir = RESULTS if corpus == "main" else RESULTS.parent / "asr_utts"
    rdir.mkdir(parents=True, exist_ok=True)
    (rdir / f"{name}.jsonl").write_text(out)


def summarize(name):
    path = RESULTS / f"{name}.jsonl"
    if not path.exists():
        return None
    refs = {c["name"]: c["reference"] for c in json.loads((ROOT / "corpus/manifest.json").read_text())}
    rows = [json.loads(l) for l in path.read_text().splitlines() if l.startswith("{")]
    load = next((r["ms"] for r in rows if r["event"] == "load"), None)
    per_clip = {}
    for r in rows:
        if r["event"] == "run":
            per_clip.setdefault(r["clip"], {"seconds": r["seconds"], "ms": [], "text": r["text"]})["ms"].append(r["ms"])
    clips = {}
    for clip, d in per_clip.items():
        clips[clip] = {
            "seconds": d["seconds"],
            "median_ms": statistics.median(d["ms"]),
            "wer": jiwer.wer(normalize(refs[clip]), normalize(d["text"])),
            "cased": d["text"] != d["text"].lower(),
        }
    buckets = {"short <8s": [], "mid 8-30s": [], "long >30s": []}
    for c in clips.values():
        b = "short <8s" if c["seconds"] < 8 else "mid 8-30s" if c["seconds"] <= 30 else "long >30s"
        buckets[b].append(c)
    return {"load_ms": load, "clips": clips, "buckets": {
        b: {"median_ms": statistics.median(x["median_ms"] for x in cs),
            "wer": statistics.mean(x["wer"] for x in cs)} for b, cs in buckets.items() if cs}}


def report_utts():
    """Robustness report on the 73-utterance set: catches rare decode failures."""
    refs = {c["name"]: c["reference"] for c in json.loads((ROOT / MANIFESTS["utts"]).read_text())}
    lines = ["# Robustness set (73 single utterances, 1.5-35 s)", "",
             "| variant | median ms | mean ms | mean WER % | worst WER % | clips WER>20% | cased |",
             "|---|---|---|---|---|---|---|"]
    rows_out = {}
    for name in VARIANTS:
        path = RESULTS.parent / "asr_utts" / f"{name}.jsonl"
        if not path.exists():
            continue
        per = {}
        for l in path.read_text().splitlines():
            r = json.loads(l)
            if r["event"] == "run":
                per.setdefault(r["clip"], {"ms": [], "text": r["text"]})["ms"].append(r["ms"])
        meds = [statistics.median(d["ms"]) for d in per.values()]
        wers = {c: jiwer.wer(normalize(refs[c]), normalize(d["text"])) for c, d in per.items()}
        bad = [c for c, w in wers.items() if w > 0.2]
        cased = sum(d["text"] != d["text"].lower() for d in per.values())
        rows_out[name] = bad
        lines.append(f"| {name} | {statistics.median(meds):.0f} | {statistics.mean(meds):.0f} | "
                     f"{statistics.mean(wers.values())*100:.1f} | {max(wers.values())*100:.0f} | "
                     f"{len(bad)} {' '.join(bad)} | {cased}/{len(per)} |")
    (ROOT / "results/asr_utts_summary.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


def report():
    base = summarize("baseline")
    lines = ["# ASR stage results", "",
             "Median latency per bucket (ms), mean WER (%), and delta vs baseline. "
             "Generated by `profiler/prof_asr.py --report`.", "",
             "| variant | note | short <8s | mid 8-30s | long >30s | WER short | WER mid | WER long | cased | load ms |",
             "|---|---|---|---|---|---|---|---|---|---|"]
    for name, v in VARIANTS.items():
        s = summarize(name)
        if not s:
            continue
        cells = []
        for b in ["short <8s", "mid 8-30s", "long >30s"]:
            if b not in s["buckets"]:
                cells.append("—")
                continue
            ms = s["buckets"][b]["median_ms"]
            if base and name != "baseline":
                d = (ms / base["buckets"][b]["median_ms"] - 1) * 100
                cells.append(f"{ms:.0f} ({d:+.0f}%)")
            else:
                cells.append(f"{ms:.0f}")
        wers = [f"{s['buckets'][b]['wer']*100:.1f}" if b in s["buckets"] else "—"
                for b in ["short <8s", "mid 8-30s", "long >30s"]]
        cased = sum(c["cased"] for c in s["clips"].values())
        lines.append(f"| {name} | {v['note']} | " + " | ".join(cells + wers)
                     + f" | {cased}/{len(s['clips'])} | {s['load_ms']:.0f} |")
    lines += ["", "## Per clip (median ms / WER %)", "",
              "| variant | " + " | ".join(base["clips"].keys()) + " |",
              "|---|" + "---|" * len(base["clips"])]
    for name in VARIANTS:
        s = summarize(name)
        if s:
            lines.append(f"| {name} | " + " | ".join(
                f"{s['clips'][k]['median_ms']:.0f} / {s['clips'][k]['wer']*100:.0f}" if k in s["clips"] else "—"
                for k in base["clips"]) + " |")
    out = ROOT / "results/asr_summary.md"
    out.write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("variants", nargs="*")
    ap.add_argument("--reps", type=int, default=5)
    ap.add_argument("--clips", default=None)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--report", action="store_true")
    ap.add_argument("--corpus", choices=list(MANIFESTS), default="main")
    a = ap.parse_args()
    if a.list:
        for n, v in VARIANTS.items():
            print(f"{n:12s} {v['note']}")
        return
    for n in a.variants:
        run_variant(n, a.reps, a.clips, a.corpus)
    report_utts() if a.corpus == "utts" else report()


if __name__ == "__main__":
    main()
