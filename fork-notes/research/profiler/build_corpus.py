"""Build a fixed benchmark corpus of 16 kHz mono WAV clips with reference transcripts.

Source: LibriSpeech validation-clean sample (hf-internal-testing/librispeech_asr_dummy).
Clips are built by concatenating consecutive utterances (with 300 ms gaps) until a
target duration is reached, so we get the same length buckets you hit when dictating:
short commands, single-window (<30 s) paragraphs, and multi-window rambles.
"""

import io
import json
from pathlib import Path

import numpy as np
import pyarrow.parquet as pq
import soundfile as sf

ROOT = Path(__file__).resolve().parent.parent
RAW = ROOT / "corpus" / "raw" / "libri_dummy.parquet"
OUT = ROOT / "corpus" / "clips"
SR = 16000
GAP = np.zeros(int(0.3 * SR), dtype=np.float32)

# (name, target seconds). Several clips per bucket so medians mean something.
TARGETS = [
    ("s03", 3), ("s03b", 3), ("s05", 5), ("s05b", 5),
    ("m10", 10), ("m10b", 10), ("m20", 20), ("m20b", 20), ("m28", 28),
    ("l60", 60), ("l90", 90), ("l165", 165),
]


def load_utterances():
    table = pq.read_table(RAW).to_pylist()
    utts = []
    for row in table:
        audio, sr = sf.read(io.BytesIO(row["audio"]["bytes"]), dtype="float32")
        assert sr == SR, sr
        utts.append((audio, row["text"].strip().lower()))
    return utts


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    utts = load_utterances()
    # Short targets want individual short utterances; pick by length.
    dur = lambda i: len(utts[i][0]) / SR + 0.3
    manifest = []
    used = set()
    cursor = 0
    for name, target in TARGETS:
        chosen, total = [], 0.0
        if target < 30:
            # Greedily pack unused utterances without overshooting the target
            # (and never past one 30 s Whisper window).
            limit = min(target + 1.5, 29.5)
            for i in range(len(utts)):
                if i not in used and total + dur(i) <= limit:
                    chosen.append(i)
                    total += dur(i)
                if total >= target - 0.5:
                    break
            used.update(chosen)
        else:
            while total < target:
                chosen.append(cursor % len(utts))
                total += dur(cursor % len(utts))
                cursor += 1
        pieces, text = [], []
        for i in chosen:
            pieces += [utts[i][0], GAP]
            text.append(utts[i][1])
        audio = np.concatenate(pieces[:-1])
        path = OUT / f"{name}.wav"
        sf.write(path, audio, SR, subtype="PCM_16")
        manifest.append({"name": name, "file": str(path.relative_to(ROOT)),
                         "seconds": round(len(audio) / SR, 2), "utts": chosen,
                         "reference": " ".join(text)})
        print(f"{name:6s} {len(audio)/SR:7.2f}s  {len(chosen)} utts")
    (ROOT / "corpus" / "manifest.json").write_text(json.dumps(manifest, indent=1))

    # Robustness set: every utterance on its own (1.5-35 s), for catching rare failures.
    utt_manifest = []
    for i, (audio, text) in enumerate(utts):
        path = OUT / f"u{i:02d}.wav"
        sf.write(path, audio, SR, subtype="PCM_16")
        utt_manifest.append({"name": f"u{i:02d}", "file": str(path.relative_to(ROOT)),
                             "seconds": round(len(audio) / SR, 2), "utts": [i], "reference": text})
    (ROOT / "corpus" / "manifest_utts.json").write_text(json.dumps(utt_manifest, indent=1))
    print(f"robustness set: {len(utt_manifest)} utterances")


if __name__ == "__main__":
    main()
