"""Eager-chunking seam benchmark for voxtype v1.3.2: stock vs the merged fuzzy-stitch branch.

    uv run profiler/seam13.py run       # run all variants over corpus/manifest_seam.json
    uv run profiler/seam13.py report    # score results/seam13/*.jsonl -> results/seam13_summary.md

Corpus: the long LibriSpeech clips (m28, l60, l90, l165) with 0/5/10/15/20 s of leading silence,
so the 28 s chunk grid lands on different words each time (more seams per minute of audio).

Scores:
  WER        vs the LibriSpeech reference
  chunk-WER  vs the same model run on the whole clip unchunked: only errors chunking caused
  tail ms    transcription of the audio after the last chunk = key-up latency
"""

import difflib
import json
import os
import re
import statistics
import subprocess
import sys
from pathlib import Path

import jiwer

ROOT = Path(__file__).resolve().parent.parent
MODEL = Path.home() / ".local/share/voxtype/models/ggml-large-v3-turbo-q8_0.bin"
PROMPT = "Hello, this is a dictation. It uses proper punctuation and capitalization."
MANIFEST = ROOT / "corpus/manifest_seam.json"
OUT = ROOT / "results/seam13"
STOCK = ROOT / "build/b13-stock/vt-bench13"
MERGED = ROOT / "build/b13-merged/vt-bench13"
V110 = ROOT / "build/seam/vt-bench"  # the build running live: v1.1.0 + patches/07


def toml(overlap):
    return "\n".join([f'model = "{MODEL}"', 'language = "en"', "flash_attention = true", "threads = 8",
                      f"initial_prompt = {json.dumps(PROMPT)}", "eager_chunk_secs = 28.0",
                      f"eager_overlap_secs = {overlap}"])


# name -> (bench, overlap, eager?, note)
VARIANTS = {
    "nochunk":    (STOCK, 0.0, False, "whole clip, no chunking (reference for chunk-WER)"),
    "stock":      (STOCK, 0.0, True, "stock v1.3.2: 1.5 s search, disjoint, smoothing"),
    "merged-ov0": (MERGED, 0.0, True, "merged: 6 s search, disjoint, smoothing"),
    "merged-ov1": (MERGED, 1.0, True, "merged: 6 s search, 1 s overlap + fuzzy stitch"),
    "merged-ov2": (MERGED, 2.0, True, "merged: 6 s search, 2 s overlap + fuzzy stitch"),
    "nochunk-v110": (V110, 0.0, False, "v1.1.0 whole clip (reference for the live build)"),
    "live-v110":  (V110, 2.0, True, "LIVE build: v1.1.0 + patch 07, 6 s search, 2 s overlap + fuzzy stitch"),
}
# chunk-WER reference per variant (default: v1.3.2 unchunked)
BASE = {"nochunk-v110": "nochunk-v110", "live-v110": "nochunk-v110"}


def normalize(s):
    s = s.lower().replace("-", " ")
    s = re.sub(r"[^a-z0-9' ]+", " ", s)
    return " ".join(s.split())


def run(names):
    OUT.mkdir(parents=True, exist_ok=True)
    for name in names:
        bench, overlap, eager, note = VARIANTS[name]
        print(f"[{name}] {note}", file=sys.stderr, flush=True)
        env = {**os.environ, **({"VT_EAGER": "1"} if eager else {})}
        out = subprocess.run([str(bench), "--manifest", str(MANIFEST), "--reps", "1",
                              "--whisper-toml", toml(overlap)],
                             capture_output=True, text=True, env=env, check=True).stdout
        (OUT / f"{name}.jsonl").write_text(out)


def load(name):
    p = OUT / f"{name}.jsonl"
    if not p.exists():
        return None
    return {r["clip"]: r for r in map(json.loads, p.read_text().splitlines()) if r.get("event") == "run"}


def diffs(a, b):
    """Word-level edits turning a into b, with a little context."""
    aw, bw = normalize(a).split(), normalize(b).split()
    out = []
    for op, i1, i2, j1, j2 in difflib.SequenceMatcher(None, aw, bw, autojunk=False).get_opcodes():
        if op != "equal":
            ctx = " ".join(aw[max(0, i1 - 3):i1])
            out.append(f"…{ctx} [{' '.join(aw[i1:i2]) or '∅'} → {' '.join(bw[j1:j2]) or '∅'}]")
    return out


def report():
    refs = {c["name"]: c["reference"] for c in json.loads(MANIFEST.read_text())}
    bases = {n: load(n) for n in ("nochunk", "nochunk-v110")}
    lines = ["# Eager seam benchmark, voxtype v1.3.2 (stock vs merged)", "",
             "20 clips: m28/l60/l90/l165 x 0/5/10/15/20 s leading silence; 28 s chunks; q8_0 + FA + prompt.",
             "chunk-WER = WER against the unchunked transcript (errors caused by chunking only).", "",
             "| variant | note | WER % | chunk-WER % | clips with chunk errors | words wrong vs unchunked | tail ms (median) |",
             "|---|---|---|---|---|---|---|"]
    per_base = {}
    detail = []
    for name, (_, _, _, note) in VARIANTS.items():
        runs = load(name)
        if not runs:
            continue
        wer = statistics.mean(jiwer.wer(normalize(refs[c]), normalize(r["text"])) for c, r in runs.items())
        base = bases[BASE.get(name, "nochunk")]
        if base is None:
            continue
        cw, bad, wrong = [], 0, 0
        for c, r in runs.items():
            m = jiwer.process_words(normalize(base[c]["text"]), normalize(r["text"]))
            cw.append(m.wer)
            e = m.substitutions + m.deletions + m.insertions
            wrong += e
            bad += e > 0
            per_base.setdefault(name, {}).setdefault(c.split("_")[0], []).append(jiwer.wer(normalize(refs[c]), normalize(r["text"])))
        tails = [r["tail_ms"] for r in runs.values() if r["tail_ms"]]
        lines.append(f"| {name} | {note} | {wer*100:.2f} | {statistics.mean(cw)*100:.2f} | {bad}/{len(runs)} | {wrong} | "
                     + (f"{statistics.median(tails):.0f}" if tails else "—") + " |")
        if not name.startswith("nochunk"):
            detail.append(f"\n### {name}\n")
            for c, r in runs.items():
                d = diffs(base[c]["text"], r["text"])
                if d:
                    cuts = ", ".join(f"{e:.1f}" for _, e in r.get("chunks", []))
                    detail.append(f"- **{c}** (cuts at {cuts or "?"} s): " + "; ".join(d))
    lines += ["", "## WER % by source clip (mean over the 5 offsets)", "",
              "| variant | m28 | l60 | l90 | l165 |", "|---|---|---|---|---|"]
    for name, d in per_base.items():
        lines.append(f"| {name} | " + " | ".join(f"{statistics.mean(d[k])*100:.1f}" for k in ("m28", "l60", "l90", "l165")) + " |")
    lines += ["", "## Every difference from the unchunked transcript"] + detail
    out = ROOT / "results/seam13_summary.md"
    out.write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "report"
    if cmd == "run":
        run(sys.argv[2:] or list(VARIANTS))
    report()
