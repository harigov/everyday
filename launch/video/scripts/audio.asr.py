"""Local word check for the launch film's voice takes.

ElevenLabs speech-to-text is not allowed on our key, so takes are checked with
the Parakeet v3 transducer Jatayu already downloads (sherpa-onnx). Run with a
Python that has sherpa_onnx + numpy:  python audio.asr.py a.wav [b.wav ...]
Prints one JSON object per line: {"file", "text", "tokens", "timestamps"}.
"""
import json
import os
import subprocess
import sys

import numpy as np
import sherpa_onnx

MODEL_DIR = os.path.expanduser(
    os.environ.get("PARAKEET_DIR", "~/.local/share/jatayu/models/parakeetV3")
)


def load(path):
    raw = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", path, "-ac", "1", "-ar", "16000",
         "-f", "s16le", "-"],
        check=True, capture_output=True,
    ).stdout
    return np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0


def main(paths):
    rec = sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=os.path.join(MODEL_DIR, "encoder.int8.onnx"),
        decoder=os.path.join(MODEL_DIR, "decoder.int8.onnx"),
        joiner=os.path.join(MODEL_DIR, "joiner.int8.onnx"),
        tokens=os.path.join(MODEL_DIR, "tokens.txt"),
        model_type="nemo_transducer",
        num_threads=4,
    )
    for p in paths:
        s = rec.create_stream()
        # a little silence either side helps the last word
        pad = np.zeros(8000, dtype=np.float32)
        s.accept_waveform(16000, np.concatenate([pad, load(p), pad]))
        rec.decode_stream(s)
        r = s.result
        print(json.dumps({"file": p, "text": r.text.strip(),
                          "tokens": list(r.tokens),
                          "timestamps": [round(t - 0.5, 3) for t in r.timestamps]}),
              flush=True)


if __name__ == "__main__":
    main(sys.argv[1:])
