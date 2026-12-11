#!/usr/bin/env python3
"""Live dictation latency from voxtype's own journal log.

Reads `journalctl --user -u voxtype`, pairs each "Recording stopped" with the
following "Transcribed:" and "Text pasted" lines, and prints median/mean
latency by config era and recording length. Timings only; transcripts are
never printed.

    vt_stats.py                 # whole journal
    vt_stats.py --since -2d     # last two days
"""
import argparse
import json
import re
import statistics
import subprocess
from collections import defaultdict
from datetime import datetime

ANSI = re.compile(r"\x1b\[[0-9;]*m")
LINE = re.compile(r"(\S+Z)\s+INFO (.*)")
STOP = re.compile(r"(Eager r|R)ecording stopped \(([\d.]+)s\)")
BUCKETS = [(0, 8, "<8 s"), (8, 30, "8-30 s"), (30, 60, "30-60 s"), (60, 1e9, ">60 s")]


def ts(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def era(model, eager, exe):
    name = model.rsplit("/", 1)[-1].removeprefix("ggml-").removesuffix(".bin")
    patched = " [seam patch]" if "voxtype-seam" in exe else ""
    return f"{name}{' + eager' if eager else ''}{patched}"


def takes(since):
    cmd = ["journalctl", "--user", "-u", "voxtype", "--no-pager", "-o", "json"]
    if since:
        cmd += ["--since", since]
    model = defaultdict(lambda: "?")
    open_take = {}
    exe = {}
    for line in subprocess.run(cmd, capture_output=True, text=True).stdout.splitlines():
        entry = json.loads(line)
        text = entry.get("MESSAGE", "")
        if isinstance(text, list):  # journald stores messages with ANSI escapes as bytes
            text = bytes(text).decode(errors="replace")
        m = LINE.search(ANSI.sub("", text))
        if not m:
            continue
        pid, t, msg = entry.get("_PID", ""), ts(m.group(1)), m.group(2)
        exe.setdefault(pid, entry.get("_EXE", ""))
        if msg.startswith("Loading transcription model:"):
            model[pid] = msg.split(":", 1)[1].strip()
        elif s := STOP.match(msg):
            open_take[pid] = {"stop": t, "dur": float(s.group(2)), "eager": s.group(1) == "Eager r"}
        elif msg.startswith("Transcribed:") and pid in open_take:
            open_take[pid]["text"] = t
        elif msg.startswith("Text pasted") and pid in open_take:
            k = open_take.pop(pid)
            if "text" in k:
                yield era(model[pid], k["eager"], exe[pid]), k["dur"], (k["text"] - k["stop"]).total_seconds() * 1000


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--since", help="journalctl --since value, e.g. -2d or 2026-10-07")
    args = ap.parse_args()

    rows = defaultdict(list)
    for e, dur, ms in takes(args.since):
        b = next(label for lo, hi, label in BUCKETS if lo <= dur < hi)
        rows[(e, b)].append(ms)

    print("key-up -> text ready (ms); text is on screen ~20-30 ms later\n")
    print(f"{'config':34} {'length':8} {'n':>4} {'median':>7} {'mean':>7} {'p90':>7}")
    order = {label: i for i, (_, _, label) in enumerate(BUCKETS)}
    for (e, b), v in sorted(rows.items(), key=lambda kv: (kv[0][0], order[kv[0][1]])):
        v.sort()
        p90 = v[min(len(v) - 1, int(0.9 * len(v)))]
        print(f"{e:34} {b:8} {len(v):4} {statistics.median(v):7.0f} {statistics.mean(v):7.0f} {p90:7.0f}")


if __name__ == "__main__":
    main()
