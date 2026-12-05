#!/usr/bin/env python3
"""Voice and sound for the Jatayu launch film (storyboard v2), made with ElevenLabs.

    python3 scripts/audio.py            # generate what is missing, pick, process, write manifest
    python3 scripts/audio.py --only vo  # just the dialogue (or: sfx)

Re-runnable: every API result is cached under ~/.cache/jatayu-launch/audio
(keyed by a hash of the request), so a second run spends nothing and gives the
same files. Delete a cache file to make that take again.

Needs: python3 with numpy, ffmpeg/ffprobe. The API key is read from
~/.cache/jatayu-launch/eleven.key and never printed or written elsewhere.

Words are checked locally: our key may not call ElevenLabs speech-to-text, so
each take is transcribed by scripts/audio.asr.py with the Parakeet v3 model
Jatayu downloads (sherpa-onnx in ~/.cache/jatayu-launch/asr-venv; made with uv
on first run if missing). Override with JL_ASR_PYTHON / PARAKEET_DIR.

Manual overrides: scripts/audio.picks.json, e.g.
    {"vo": {"j01_morning": "b"}, "sfx": {"ui_click": 1}}

Writes public/audio/{vo,sfx}/*.wav, vo/<id>.json (per-word times), manifest.json
and takes.json (every take's transcript and measurements, and why one won).
"""
import argparse
import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
OUT = ROOT / "public" / "audio"
VO_DIR = OUT / "vo"
SFX_DIR = OUT / "sfx"
CACHE = Path(os.environ.get("JL_AUDIO_CACHE", "~/.cache/jatayu-launch/audio")).expanduser()
WORK = CACHE / "work"
KEY_FILE = Path(os.environ.get("JL_ELEVEN_KEY", "~/.cache/jatayu-launch/eleven.key")).expanduser()
ASR_PY = Path(os.environ.get("JL_ASR_PYTHON", "~/.cache/jatayu-launch/asr-venv/bin/python")).expanduser()
ASR_SCRIPT = HERE / "audio.asr.py"
PICKS_FILE = HERE / "audio.picks.json"
API = "https://api.elevenlabs.io/v1"
SR = 48000

VO_LUFS, VO_TP = -16.0, -1.5
EDGE = 0.06  # silence left before the first and after the last sound of a line

# ----------------------------------------------------------------- casting --

VOICES = {
    "jatayu": {"id": "pFZP5JQG7iQjIQuC4Bku", "name": "Lily - Velvety Actress"},
    "sam": {"id": "SAz9YHcvj6GT2YYXdXww", "name": "River - Relaxed, Neutral"},
    "clara": {"id": "XrExE9yKIg1WjnnlVkGX", "name": "Matilda - Knowledgable, Professional"},
}

# Words per second over the spoken span: Jatayu unhurried but not slow.
PACE = {"jatayu": (2.3, 3.1), "sam": (2.4, 3.4), "clara": (2.6, 3.5)}

# Three takes per line on eleven_v4 (the bake-off winner: right words, clean
# tails, the most natural pitch movement; v3 truncated its last syllable and
# multilingual_v2 was flatter). Takes differ by seed and stability. If no take
# has the exact words, a second round tries eleven_multilingual_v2.
MODEL = "eleven_v4"
FALLBACK_MODEL = "eleven_multilingual_v2"
TAKES = {
    "jatayu": [("a", 0.45, 111), ("b", 0.55, 222), ("c", 0.65, 333)],
    "sam": [("a", 0.35, 111), ("b", 0.45, 222), ("c", 0.55, 333)],
    "clara": [("a", 0.35, 111), ("b", 0.45, 222), ("c", 0.55, 333)],
}

# text = the line as shown (subtitles, words file); say = what the model reads.
LINES = [
    {"id": "j01_morning", "voice": "jatayu",
     "text": "Good morning, Sam. Your morning's clear until one — a good time to finish the chapter four sketches."},
    {"id": "j02_weekly", "voice": "jatayu",
     "text": "Four meetings this week — Thursday's the big one, with Ana at eleven. Screen time ran high last week; "
             "Wednesday evening is free, if you want it screen-free. And your car insurance is due on Thursday."},
    {"id": "s01_keepfree", "voice": "sam", "text": "Keep Wednesday evening free."},
    # The podcast is read with a lead-in and a tail so it starts mid-flow and
    # "story" carries on rather than lands; both are cut off afterwards.
    {"id": "p01_podcast", "voice": "clara", "podcast": True,
     "text": "...and people love to say the Stoics were all about control — what you can change, what you can't. "
             "But I think that's only half the story—",
     "say": "It's such a quotable philosophy, and people love to say the Stoics were all about control — what you "
            "can change, what you can't. But I think that's only half the story when it comes to Seneca.",
     "keep": ("and", "story")},
    {"id": "s02_stoics", "voice": "sam", "text": "She says the Stoics were mostly about control. Is that fair?"},
    {"id": "j03_seneca", "voice": "jatayu",
     "text": "Mostly. Though Seneca leans more on time than control. You wrote about Seneca and time in your journal last month."},
    {"id": "s03_bringup", "voice": "sam", "text": "Hm. Bring that up with Ana on Thursday."},
    {"id": "j04_added", "voice": "jatayu", "text": "Added. It'll be on your brief for Thursday."},
    {"id": "j05_call", "voice": "jatayu", "phone": True,
     "text": "I've read all three. The second fits the budget, but its timeline clashes with your trip in March. "
             "Want me to ask them for April, and copy Ana?"},
    {"id": "s04_yes", "voice": "sam", "text": "Yes, do that."},
    {"id": "j06_approve", "voice": "jatayu", "phone": True, "text": "Drafted. You'll need to approve that in our chat."},
]

# ------------------------------------------------------------------- sound --
# kind: oneshot (trimmed tight), timed (trimmed, tail kept), loop (left whole).
# lufs: where it sits; one-shots are measured over the 400 ms block that holds
# them. Beds are quieter than the -24..-20 band because they are meant to be
# barely there.
SFX = {
    "ui_click": dict(kind="oneshot", dur=0.5, lufs=-22, influence=0.7, max_len=0.35,
                     prompt="a single soft click on a laptop trackpad, close and dry, clean premium interface sound, subtle, no reverb"),
    "ui_tap": dict(kind="oneshot", dur=0.5, lufs=-25, influence=0.7, max_len=0.3,
                   prompt="a very soft light tap on a glass trackpad, single, delicate, dry, minimal interface sound"),
    "key_typing": dict(kind="timed", dur=3.0, lufs=-26, influence=0.6,
                       prompt="light quiet typing on a modern laptop keyboard, steady relaxed pace, soft low-profile keys, close and clean, not a mechanical keyboard, no voices"),
    "whoosh_soft": dict(kind="timed", dur=0.8, lufs=-23, influence=0.6,
                        prompt="a gentle airy whoosh transition, soft and smooth, short, subtle and premium, no impact, no tones"),
    "whoosh_slide": dict(kind="timed", dur=1.2, lufs=-22, influence=0.6,
                         prompt="a soft airy swell as glass panels slide together, smooth rising whoosh that settles gently, subtle premium transition, no impact, no tones"),
    "card_pop": dict(kind="oneshot", dur=0.5, lufs=-23, influence=0.6, max_len=0.5,
                     prompt="a tiny soft pop with a delicate glassy chime as a card appears on screen, gentle premium interface sound, very short"),
    "phone_ring": dict(kind="timed", dur=4.0, lufs=-21, influence=0.55,
                       prompt="a gentle modern phone ringtone, soft warm synth plucks playing a simple calm rising three-note phrase that repeats, clean and pleasant, original melody"),
    "sent_swoosh": dict(kind="oneshot", dur=0.6, lufs=-23, influence=0.6, max_len=0.6,
                        prompt="a soft quick swoosh of a message being sent, light airy upward whoosh, subtle and premium, short"),
    "lock_click": dict(kind="oneshot", dur=0.6, lufs=-22, influence=0.6, max_len=0.45,
                       prompt="a soft mechanical latch clicking shut, small precise lock click, muted and solid, premium, dry"),
    "notification": dict(kind="oneshot", dur=1.2, lufs=-22, influence=0.6, max_len=1.2,
                         prompt="a soft single notification chime, one warm glassy tone, gentle short decay, premium interface sound"),
    "street_ambience": dict(kind="loop", dur=10.0, lufs=-27, influence=0.5,
                            prompt="quiet ambience of a Lisbon city street on a calm morning, birds chirping, a distant tram rolling on rails far away, light breeze, faint far-off footsteps, no music, no close voices"),
    "room_tone": dict(kind="loop", dur=10.0, lufs=-34, influence=0.5,
                      prompt="very quiet indoor room tone, the soft still air of a calm apartment, faint distant city hush through a window, no hum, no voices, no music"),
}
SFX_VARIANTS = 2
SFX_TP = -1.0
SFX_TP_ONESHOT = -3.0  # clicks stay under the dialogue's peaks

# --------------------------------------------------------------------- api --

_KEY = None


def api_key():
    global _KEY
    if _KEY is None:
        _KEY = KEY_FILE.read_text().strip()
    return _KEY


def post(path, body):
    data = json.dumps(body).encode()
    for attempt in range(6):
        req = urllib.request.Request(API + path, data=data, method="POST",
                                     headers={"xi-api-key": api_key(), "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=240) as r:
                return r.read()
        except urllib.error.HTTPError as e:
            msg = e.read()[:400].decode("utf-8", "replace")
            if e.code in (429, 500, 502, 503, 504) and attempt < 5:
                time.sleep(1.5 * 2 ** attempt)
                continue
            raise RuntimeError(f"POST {path.split('?')[0]} -> HTTP {e.code}: {msg}") from None
        except (urllib.error.URLError, TimeoutError):
            if attempt < 5:
                time.sleep(2 ** attempt)
                continue
            raise


def digest(*parts):
    return hashlib.sha1(json.dumps(parts, sort_keys=True).encode()).hexdigest()[:16]


def tts(voice_id, text, model, settings, seed):
    """One take: (wav path, character alignment). Cached."""
    path = f"/text-to-speech/{voice_id}/with-timestamps?output_format=wav_48000"
    body = {"text": text, "model_id": model, "voice_settings": settings, "seed": seed}
    h = digest(path, body)
    wav, al = CACHE / "tts" / f"{h}.wav", CACHE / "tts" / f"{h}.align.json"
    if not wav.exists() or not al.exists():
        d = json.loads(post(path, body))
        wav.parent.mkdir(parents=True, exist_ok=True)
        al.write_text(json.dumps(d["alignment"]))
        tmp = wav.with_suffix(".part")
        tmp.write_bytes(base64.b64decode(d["audio_base64"]))
        tmp.rename(wav)
        print(f"  made take {h} ({model}, seed {seed})", flush=True)
    return wav, json.loads(al.read_text())


def sound(name, cfg, variant):
    body = {"text": cfg["prompt"], "duration_seconds": cfg["dur"], "prompt_influence": cfg["influence"],
            "model_id": "eleven_text_to_sound_v2"}
    if cfg["kind"] == "loop":
        body["loop"] = True
    path = "/sound-generation?output_format=wav_48000"
    h = digest(path, body, variant)
    wav = CACHE / "sfx" / f"{name}-{variant}-{h}.wav"
    if not wav.exists():
        raw = post(path, body)
        wav.parent.mkdir(parents=True, exist_ok=True)
        tmp = wav.with_suffix(".part")
        tmp.write_bytes(raw)
        tmp.rename(wav)
        print(f"  made {name} variant {variant}", flush=True)
    return wav

# ------------------------------------------------------------------- audio --


def run(args):
    r = subprocess.run([str(a) for a in args], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{args[0]} failed: {r.stderr[-800:]}")
    return r


def load(path, sr=SR, mono=True):
    args = ["ffmpeg", "-v", "error", "-i", str(path)] + (["-ac", "1"] if mono else []) + ["-ar", str(sr), "-f", "f32le", "-"]
    return np.frombuffer(subprocess.run(args, capture_output=True, check=True).stdout, dtype=np.float32)


def duration(path):
    return float(run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path]).stdout)


def env_db(x, sr=SR, hop=0.01):
    n = int(sr * hop)
    m = len(x) // n
    if m == 0:
        return np.array([-120.0])
    return 10 * np.log10(np.mean(x[: m * n].reshape(m, n) ** 2, axis=1) + 1e-12)


def f0_semitone_sd(x16):
    """Spread of pitch over voiced frames in semitones: a rough 'flat vs alive' measure."""
    sr, hop, win = 16000, 160, 640
    w = np.hanning(win)
    out = []
    for i in range(0, len(x16) - win, hop):
        f = x16[i:i + win] * w
        if np.sqrt(np.mean(f ** 2)) < 0.01:
            continue
        ac = np.correlate(f, f, "full")[win - 1:]
        lo, hi = sr // 400, sr // 70
        k = lo + int(np.argmax(ac[lo:hi]))
        if ac[k] > 0.35 * ac[0]:
            out.append(sr / k)
    if len(out) < 10:
        return 0.0
    f = np.array(out)
    st = 12 * np.log2(f / np.median(f))
    st = st[np.abs(st) < 12]  # drop octave slips
    return float(np.std(st))


def speech_bounds(db, hop=0.01, rel=45.0, floor=-62.0):
    thr = max(floor, float(db.max()) - rel)
    idx = np.where(db > thr)[0]
    return idx[0] * hop, (idx[-1] + 1) * hop


def gaps(db, hop=0.01, rel=35.0, min_gap=0.15):
    thr = float(db.max()) - rel
    on = db > thr
    idx = np.where(on)[0]
    out, run_ = [], 0
    for v in on[idx[0]: idx[-1] + 1]:
        if v:
            if run_ * hop >= min_gap:
                out.append(round(run_ * hop, 2))
            run_ = 0
        else:
            run_ += 1
    return out


def ffmpeg_af(src, dst, af, channels=1, codec="pcm_f32le", extra_in=()):
    dst.parent.mkdir(parents=True, exist_ok=True)
    run(["ffmpeg", "-y", "-v", "error", "-i", src, *extra_in, "-af", af, "-ar", SR, "-ac", channels, "-c:a", codec, dst])


def cut(src, dst, start, end, fade_in=0.01, fade_out=0.015, channels=1):
    d = end - start
    af = (f"atrim=start={start:.4f}:end={end:.4f},asetpts=PTS-STARTPTS,"
          f"afade=t=in:d={fade_in},afade=t=out:st={max(0.0, d - fade_out):.4f}:d={fade_out}")
    ffmpeg_af(src, dst, af, channels)


def measure(path, pad_to=3.5):
    """Integrated loudness and true peak; short files are padded with silence
    (gated out of the measurement) so ebur128 has whole blocks to work with."""
    d = duration(path)
    r = run(["ffmpeg", "-hide_banner", "-nostats", "-i", path, "-af",
             f"apad=whole_dur={max(d, pad_to):.3f},ebur128=peak=true", "-f", "null", "-"])
    tail = r.stderr[r.stderr.rfind("Summary:"):]
    i = float(re.search(r"I:\s+(-?[\d.]+|-inf) LUFS", tail).group(1))
    p = re.search(r"Peak:\s+(-?[\d.]+|-inf) dBFS", tail).group(1)
    return i, float(p)


def gain(src, dst, db, channels):
    ffmpeg_af(src, dst, f"volume={db:.3f}dB", channels, codec="pcm_s16le")


def loudnorm(src, dst, target=VO_LUFS, tp=VO_TP, channels=1):
    """Two-pass loudnorm (linear). Padded to 3.5 s so short lines stay linear,
    then trimmed back to the exact length so word times still hold."""
    d = duration(src)
    n = round(d * SR)
    pad = f"apad=whole_dur={max(d, 3.5):.3f}"
    r = run(["ffmpeg", "-hide_banner", "-nostats", "-i", src, "-af",
             f"{pad},loudnorm=I={target}:TP={tp}:LRA=11:print_format=json", "-f", "null", "-"])
    m = json.loads(r.stderr[r.stderr.rfind("{"):r.stderr.rfind("}") + 1])
    af = (f"{pad},loudnorm=I={target}:TP={tp}:LRA=11:measured_I={m['input_i']}:measured_TP={m['input_tp']}:"
          f"measured_LRA={m['input_lra']}:measured_thresh={m['input_thresh']}:offset={m['target_offset']}:"
          f"linear=true:print_format=json,aresample={SR},atrim=end_sample={n}")
    r2 = run(["ffmpeg", "-y", "-hide_banner", "-nostats", "-i", src, "-af", af, "-ar", SR, "-ac", channels,
              "-c:a", "pcm_s16le", dst])
    m2 = json.loads(r2.stderr[r2.stderr.rfind("{"):r2.stderr.rfind("}") + 1])
    kind = m2.get("normalization_type")
    i_out, p_out = measure(dst)
    if kind != "linear":
        # Too peaky to reach the target linearly: plain gain, capped at the peak limit.
        i_in, p_in = measure(src)
        g = min(target - i_in, tp - p_in)
        gain(src, dst, g, channels)
        i_out, p_out = measure(dst)
        kind = f"gain {g:+.1f} dB (loudnorm went {kind})"
    elif abs(i_out - target) > 0.2:
        # loudnorm's own measure of a padded short file differs a little from
        # ebur128's; settle the last few tenths with plain gain if peaks allow.
        g = min(target - i_out, tp - p_out)
        if abs(g) > 0.05:
            fixed = WORK / f"{Path(dst).stem}.trim-gain.wav"
            gain(dst, fixed, g, channels)
            shutil.move(fixed, dst)
            i_out, p_out = measure(dst)
            kind = f"linear, then {g:+.2f} dB"
    return {"lufs": round(i_out, 1), "true_peak": round(p_out, 1), "method": kind}


def master(src, dst, target=VO_LUFS, tp=VO_TP, channels=1):
    """Dialogue: speech peaks sit ~17 dB over its loudness, so -16 LUFS under
    a -1.5 dBTP ceiling needs a little help first -- gentle compression, gain
    to the target, a look-ahead limiter (delay compensated, so word times hold)
    -- and then the two-pass loudnorm stays linear."""
    n = round(duration(src) * SR)
    pre = WORK / f"{Path(dst).stem}.comp.wav"
    ffmpeg_af(src, pre, "acompressor=threshold=-24dB:ratio=2.2:knee=6:attack=6:release=160:makeup=1", channels)
    i, _ = measure(pre)
    lim = WORK / f"{Path(dst).stem}.lim.wav"
    ffmpeg_af(pre, lim, f"volume={target - i:.3f}dB,alimiter=limit={10 ** ((tp - 1.0) / 20):.4f}:attack=3:"
                        f"release=60:level=disabled:latency=1,atrim=end_sample={n}", channels)
    return loudnorm(lim, dst, target, tp, channels)


def normalize_sfx(src, dst, target, channels, tp=SFX_TP):
    """Linear gain to the target loudness, never past the true-peak limit."""
    i_in, p_in = measure(src)
    g = min(target - i_in, tp - p_in)
    gain(src, dst, g, channels)
    i_out, p_out = measure(dst)
    return {"lufs": round(i_out, 1), "true_peak": round(p_out, 1), "gain_db": round(g, 1)}


def phone_band(src, dst):
    af = ("highpass=f=300:poles=2,highpass=f=300:poles=2,lowpass=f=3400:poles=2,lowpass=f=3400:poles=2,"
          "equalizer=f=1700:t=q:w=1.1:g=2.5,"
          "acompressor=threshold=0.08:ratio=3:attack=5:release=80:makeup=1.5")
    ffmpeg_af(src, dst, af)


def room_ir(path, rt60=0.38, length=0.6):
    """A small living room: a few early reflections and a soft, darkening tail."""
    if path.exists():
        return path
    rng = np.random.default_rng(5)
    n = int(SR * length)
    t = np.arange(n) / SR
    tail = rng.standard_normal(n) * np.exp(-6.91 * t / rt60)
    a = np.exp(-2 * np.pi * 3500 / SR)  # one-pole low-pass: walls eat the highs
    for i in range(1, n):
        tail[i] = (1 - a) * tail[i] + a * tail[i - 1]
    tail[: int(0.012 * SR)] = 0
    ir = tail / np.sqrt(np.sum(tail ** 2)) * 0.6
    for ms, g in ((5.5, 0.45), (9.0, 0.32), (13.5, 0.25), (19.0, 0.18), (26.0, 0.12)):
        ir[int(ms / 1000 * SR)] += g
    path.parent.mkdir(parents=True, exist_ok=True)
    raw = path.with_suffix(".f32")
    raw.write_bytes(ir.astype(np.float32).tobytes())
    run(["ffmpeg", "-y", "-v", "error", "-f", "f32le", "-ar", SR, "-ac", 1, "-i", raw, "-c:a", "pcm_f32le", path])
    raw.unlink()
    return path


def speaker_room(src, dst, tail=0.45):
    """A podcast heard from a laptop speaker across the room: band-limited,
    a little boxy, and in the room. The room is let ring after the cut."""
    ir = room_ir(WORK / "room_ir_v1.wav")
    fc = (f"[0:a]apad=pad_dur={tail},highpass=f=170:poles=2,lowpass=f=7000:poles=2,"
          "equalizer=f=380:t=q:w=1.0:g=-2,equalizer=f=1100:t=q:w=1.4:g=1.5,equalizer=f=2700:t=q:w=1.2:g=2,"
          "asplit=2[d][w];[w][1:a]afir[r];[d][r]amix=inputs=2:weights='1 0.55':normalize=0[o]")
    dst.parent.mkdir(parents=True, exist_ok=True)
    run(["ffmpeg", "-y", "-v", "error", "-i", src, "-i", ir, "-filter_complex", fc, "-map", "[o]",
         "-ar", SR, "-ac", 1, "-c:a", "pcm_f32le", dst])

# --------------------------------------------------------------------- asr --


def ensure_asr():
    if ASR_PY.exists():
        return True
    uv = shutil.which("uv")
    if not uv:
        return False
    venv = ASR_PY.parent.parent
    print(f"  making the ASR venv at {venv}", flush=True)
    try:
        run([uv, "venv", "-q", "--python", "3.12", venv])
        subprocess.run([uv, "pip", "install", "-q", "sherpa-onnx", "numpy"], check=True,
                       env={**os.environ, "VIRTUAL_ENV": str(venv)}, capture_output=True)
    except Exception as e:  # noqa: BLE001
        print(f"  ASR venv failed: {e}", flush=True)
        return False
    return ASR_PY.exists()


def transcribe(paths):
    """{path: text}; empty when no local ASR is available."""
    paths = [str(p) for p in paths]
    if not paths or not ensure_asr():
        return {}
    r = subprocess.run([str(ASR_PY), "-I", str(ASR_SCRIPT), *paths], capture_output=True, text=True)
    if r.returncode:
        print(f"  ASR failed: {r.stderr[-400:]}", flush=True)
        return {}
    return {d["file"]: d["text"] for d in map(json.loads, r.stdout.splitlines())}


NUMBERS = {"1": "one", "3": "three", "4": "four", "11": "eleven"}
SAME = {"anna": "ana", "hmm": "hm", "hmmm": "hm", "mm": "hm", "mmm": "hm"}


def norm_words(s):
    s = s.lower().replace("\u2019", "'").replace("\u2014", " ").replace("\u2013", " ").replace("-", " ")
    s = re.sub(r"[^a-z0-9' ]+", " ", s)
    out = []
    for w in s.split():
        w = w.strip("'")
        w = NUMBERS.get(w, w)
        w = SAME.get(w, w)
        if w:
            out.append(w)
    return out


def word_errors(a, b):
    a, b = norm_words(a), norm_words(b)
    d = list(range(len(b) + 1))
    for i in range(1, len(a) + 1):
        prev, d[0] = d[0], i
        for j in range(1, len(b) + 1):
            cur = d[j]
            d[j] = min(d[j] + 1, d[j - 1] + 1, prev + (a[i - 1] != b[j - 1]))
            prev = cur
    return d[len(b)]

# ------------------------------------------------------------------- words --


def words_from_alignment(al):
    """Per-word start/end from ElevenLabs' character alignment. A word's time
    spans its letters (not trailing punctuation, which is pause); punctuation
    standing alone (an em dash) joins the word before it."""
    toks, cur = [], None
    for c, s, e in zip(al["characters"], al["character_start_times_seconds"], al["character_end_times_seconds"]):
        if c.isspace():
            if cur:
                toks.append(cur)
            cur = None
            continue
        if cur is None:
            cur = {"word": "", "start": None, "end": None}
        cur["word"] += c
        if c.isalnum() or c == "'" or c == "\u2019":
            if cur["start"] is None:
                cur["start"] = s
            cur["end"] = e
    if cur:
        toks.append(cur)
    words = []
    for t in toks:
        if t["start"] is None:
            if words:
                words[-1]["word"] += t["word"]
            continue
        words.append(t)
    return words


def shift_words(words, offset, dur):
    out = []
    for w in words:
        s = min(max(w["start"] - offset, 0.0), dur)
        e = min(max(w["end"] - offset, 0.0), dur)
        out.append({"word": w["word"], "start": round(s, 3), "end": round(e, 3)})
    return out


def pauses(db, hop=0.01, rel=35.0, min_gap=0.15):
    """(start, end) of each pause inside the speech, in seconds."""
    on = db > float(db.max()) - rel
    idx = np.where(on)[0]
    out, i = [], idx[0]
    while i <= idx[-1]:
        if on[i]:
            i += 1
            continue
        j = i
        while j <= idx[-1] and not on[j]:
            j += 1
        if (j - i) * hop >= min_gap:
            out.append((i * hop, j * hop))
        i = j
    return out


def refine_words(words, wav):
    """ElevenLabs' alignment comes in 80 ms steps and runs up to ~0.2 s off
    around pauses. Pin it to the audio: the first word starts at the real
    onset, the last ends at the real end, and each pause heard in the audio
    becomes the gap between the two words the alignment puts nearest it
    (punctuation preferred); times in between are stretched to fit."""
    if not words:
        return words, 0
    db = env_db(load(wav))
    onset, end = speech_bounds(db)
    anchors = [(words[0]["start"], onset), (words[-1]["end"], end)]
    used = set()
    for p0, p1 in pauses(db):
        best, best_cost = None, 0.35
        for k in range(len(words) - 1):
            if k in used:
                continue
            g0, g1 = words[k]["end"], words[k + 1]["start"]
            cost = abs((g0 + g1) / 2 - (p0 + p1) / 2) - max(0.0, min(g1, p1) - max(g0, p0))
            if re.search(r"[,.;:?!—]$", words[k]["word"]):
                cost -= 0.1
            if cost < best_cost:
                best, best_cost = k, cost
        if best is not None:
            used.add(best)
            anchors += [(words[best]["end"], p0), (words[best + 1]["start"], p1)]
    anchors.sort()
    xs, ys = [], []
    for a, b in anchors:  # keep both sides strictly increasing
        if xs and (a <= xs[-1] or b <= ys[-1]):
            continue
        xs.append(a)
        ys.append(b)
    warp = lambda t: float(np.interp(t, xs, ys))  # noqa: E731
    out = [{"word": w["word"], "start": round(warp(w["start"]), 3), "end": round(warp(w["end"]), 3)} for w in words]
    return out, len(used)

# ---------------------------------------------------------------- dialogue --


def analyse_take(wav, al, text, voice, asr_text):
    x = load(wav)
    db = env_db(x)
    start, end = speech_bounds(db)
    n_words = len(norm_words(text))
    span = max(end - start, 0.1)
    words = words_from_alignment(al)
    m = {
        "duration": round(len(x) / SR, 2),
        "speech": [round(start, 2), round(end, 2)],
        "pace": round(n_words / span, 2),
        "gaps": gaps(db),
        "peak": round(20 * np.log10(np.max(np.abs(x)) + 1e-9), 1),
        "tail_db": round(float(db[-3:].max()), 1),
        "f0_sd": round(f0_semitone_sd(load(wav, sr=16000)), 2),
        "align_end_gap": round(end - words[-1]["end"], 2) if words else None,
        "asr": asr_text,
        "word_errors": word_errors(text, asr_text) if asr_text is not None else None,
    }
    m["max_gap"] = max(m["gaps"], default=0.0)
    m["n_words"] = n_words
    return m


def score_take(m, voice):
    why = []
    if m["word_errors"] is None:
        s = 0.0
        why.append("words unverified")
    elif m["word_errors"]:
        return -100.0 - 10 * m["word_errors"], [f"{m['word_errors']} word(s) wrong"]
    else:
        s = 0.0
    lo, hi = PACE[voice]
    if m["n_words"] >= 5:
        if m["pace"] < lo:
            s -= (lo - m["pace"]) * 10
            why.append("slow")
        if m["pace"] > hi:
            s -= (m["pace"] - hi) * 10
            why.append("fast")
        s -= abs(m["pace"] - (lo + hi) / 2)
    if m["max_gap"] > 0.9:
        s -= (m["max_gap"] - 0.9) * 10
        why.append("long pause")
    if m["tail_db"] > -50:
        s -= 5
        why.append("abrupt end")
    if m["peak"] > -0.5:
        s -= 3
        why.append("near clipping")
    if m["f0_sd"] < 3.0:
        s -= (3.0 - m["f0_sd"]) * 3
        why.append("flat")
    if m["f0_sd"] > 7.5:
        s -= (m["f0_sd"] - 7.5) * 3
        why.append("over-animated")
    if m["align_end_gap"] is not None and abs(m["align_end_gap"]) > 0.4:
        s -= 2
        why.append("alignment off")
    return round(s, 2), why or ["clean"]


def take_list(line, model, takes):
    v = VOICES[line["voice"]]
    say = line.get("say", line["text"])
    out = []
    for tid, stab, seed in takes:
        settings = {"stability": stab, "similarity_boost": 0.8}
        if model == FALLBACK_MODEL:
            settings.update({"style": 0.1, "use_speaker_boost": True})
        out.append({"take": tid if model == MODEL else f"{tid}2", "model": model, "settings": settings, "seed": seed,
                    "voice_id": v["id"], "say": say})
    return out


def make_takes(jobs):
    def one(t):
        t["wav"], t["alignment"] = tts(t["voice_id"], t["say"], t["model"], t["settings"], t["seed"])
        return t
    with ThreadPoolExecutor(3) as ex:
        return list(ex.map(one, jobs))


def pick(line, takes, picks):
    forced = picks.get("vo", {}).get(line["id"])
    ranked = sorted(takes, key=lambda t: -t["score"])
    if forced:
        for t in takes:
            if t["take"] == forced:
                return t, f"pinned in {PICKS_FILE.name}"
    return ranked[0], "best score"


def process_line(line, t, report):
    """Trim, normalise, words file; phone version when asked."""
    lid = line["id"]
    WORK.mkdir(parents=True, exist_ok=True)
    words = words_from_alignment(t["alignment"])
    start, end = t["metrics"]["speech"]
    src_dur = t["metrics"]["duration"]
    a = max(0.0, start - EDGE)
    b = min(src_dur, end + EDGE)
    trimmed = WORK / f"{lid}.trim.wav"
    cut(t["wav"], trimmed, a, b)
    dst = VO_DIR / f"{lid}.wav"
    level = master(trimmed, dst)
    dur = duration(dst)
    entry = {"file": f"vo/{lid}.wav", "duration": round(dur, 3), "voice": VOICES[line["voice"]]["name"],
             "voice_id": VOICES[line["voice"]]["id"], "speaker": line["voice"], "text": line["text"],
             "words_file": f"vo/{lid}.json", "model": t["model"], "take": t["take"], "seed": t["seed"],
             "stability": t["settings"]["stability"], **level}
    timed, pinned = refine_words(shift_words(words, a, dur), trimmed)
    entry["pauses_pinned"] = pinned
    (VO_DIR / f"{lid}.json").write_text(json.dumps(
        {"text": line["text"], "words": timed, "duration": round(dur, 3)}, indent=1) + "\n")
    if line.get("phone"):
        banded = WORK / f"{lid}.phone.wav"
        phone_band(trimmed, banded)
        pdst = VO_DIR / f"{lid}_phone.wav"
        plevel = master(banded, pdst)
        entry["phone_file"] = f"vo/{lid}_phone.wav"
        entry["phone_lufs"] = plevel["lufs"]
    report["vo"][lid]["output"] = entry
    return entry


def process_podcast(line, t, report):
    """Cut the read so it starts on "and" and stops just after "story", as if
    the player was paused there; then a dry version and a from-the-speaker one."""
    lid = line["id"]
    words = words_from_alignment(t["alignment"])
    bare = [re.sub(r"[^a-z']", "", w["word"].lower()) for w in words]
    first, last = line["keep"]
    i0 = bare.index(first)
    i1 = bare.index(last, i0)
    prev_end = words[i0 - 1]["end"] if i0 else 0.0
    a = max(prev_end + 0.02, words[i0]["start"] - 0.06)
    nxt = words[i1 + 1]["start"] if i1 + 1 < len(words) else t["metrics"]["duration"]
    # Try cut points from the gap between "story" and the next word backwards
    # until the transcript stops at "story" with no trace of what follows.
    expect = " ".join(w["word"] for w in words[i0:i1 + 1])
    candidates = [(words[i1]["end"] + nxt) / 2, words[i1]["end"] + 0.01, words[i1]["end"] - 0.02]
    trial = []
    for k, b in enumerate(candidates):
        p = WORK / f"{lid}.cut{k}.wav"
        cut(t["wav"], p, a, b, fade_in=0.015, fade_out=0.03)
        trial.append((b, p))
    heard = transcribe([p for _, p in trial])
    chosen = None
    for b, p in trial:
        h = heard.get(str(p))
        if h is None or word_errors(expect, h) == 0:
            chosen = (b, p, h)
            break
    if chosen is None:
        b, p = trial[-1]
        chosen = (b, p, heard.get(str(p)))
        print(f"  ! {lid}: no cut point transcribed cleanly; using the earliest", flush=True)
    b, cutwav, heard_text = chosen
    clean = VO_DIR / f"{lid}.wav"
    level = master(cutwav, clean)
    dur = duration(clean)
    kept, pinned = refine_words(shift_words(words[i0:i1 + 1], a, dur), cutwav)
    kept[0]["word"] = "..." + kept[0]["word"]
    kept[-1]["word"] = kept[-1]["word"].rstrip(".,") + "\u2014"
    (VO_DIR / f"{lid}.json").write_text(json.dumps({"text": line["text"], "words": kept, "duration": round(dur, 3)},
                                                    indent=1) + "\n")
    roomed = WORK / f"{lid}.speaker.wav"
    speaker_room(cutwav, roomed)
    speaker = VO_DIR / f"{lid}_speaker.wav"
    slevel = master(roomed, speaker)
    sdur = duration(speaker)
    entry = {"file": f"vo/{lid}.wav", "duration": round(dur, 3), "voice": VOICES["clara"]["name"],
             "voice_id": VOICES["clara"]["id"], "speaker": "clara", "text": line["text"],
             "words_file": f"vo/{lid}.json", "speaker_file": f"vo/{lid}_speaker.wav",
             "model": t["model"], "take": t["take"], "seed": t["seed"], "stability": t["settings"]["stability"],
             **level}
    podcast = {
        "id": lid, "show": "Lantern", "host": "Clara Mendes", "episode": "Seneca and the shortness of life",
        "file": entry["file"], "duration": entry["duration"], "words_file": entry["words_file"],
        "speaker_file": entry["speaker_file"], "speaker_duration": round(sdur, 3), "speaker_lufs": slevel["lufs"],
        "note": ("Read with a lead-in and a tail, cut to start on 'and' and stop just after 'story' as if paused. "
                 "speaker_file is the same cut heard from a speaker in the room (band-limited, room reverb), "
                 f"with {sdur - dur:.2f} s of room ring after the cut; words_file times hold for both."),
        "cut_verified_text": heard_text,
    }
    report["vo"][lid]["output"] = entry
    report["vo"][lid]["cut"] = {"start": round(a, 3), "end": round(b, 3), "heard": heard_text}
    return entry, podcast


def do_vo(picks, report):
    print("dialogue: takes", flush=True)
    jobs = {line["id"]: take_list(line, MODEL, TAKES[line["voice"]]) for line in LINES}
    flat = make_takes([t for ts in jobs.values() for t in ts])
    print("dialogue: checking words", flush=True)
    heard = transcribe([t["wav"] for t in flat])
    if not heard:
        print("  ! no local ASR: words are not verified", flush=True)

    def judge(line, ts):
        for t in ts:
            t["metrics"] = analyse_take(t["wav"], t["alignment"], t["say"], line["voice"], heard.get(str(t["wav"])))
            t["score"], t["why"] = score_take(t["metrics"], line["voice"])

    manifest_vo, podcast = {}, {}
    for line in LINES:
        ts = jobs[line["id"]]
        judge(line, ts)
        if heard and all(t["metrics"]["word_errors"] for t in ts):
            print(f"  {line['id']}: no exact take on {MODEL}; trying {FALLBACK_MODEL}", flush=True)
            more = make_takes(take_list(line, FALLBACK_MODEL, TAKES[line["voice"]]))
            h2 = transcribe([t["wav"] for t in more])
            heard.update(h2)
            judge(line, more)
            ts += more
        best, reason = pick(line, ts, picks)
        report["vo"][line["id"]] = {
            "text": line["text"], "say": ts[0]["say"], "chosen": best["take"], "reason": reason,
            "takes": [{"take": t["take"], "model": t["model"], "seed": t["seed"],
                       "stability": t["settings"]["stability"], "score": t["score"], "why": t["why"],
                       "cache": t["wav"].name, **t["metrics"]} for t in ts],
        }
        print(f"  {line['id']}: take {best['take']} ({best['score']}, {', '.join(best['why'])}) "
              f"heard: {best['metrics']['asr']}", flush=True)
        if line.get("podcast"):
            entry, podcast = process_podcast(line, best, report)
        else:
            entry = process_line(line, best, report)
        entry["verified_text"] = best["metrics"]["asr"] if not line.get("podcast") else \
            report["vo"][line["id"]]["cut"]["heard"]
        manifest_vo[line["id"]] = entry
    return manifest_vo, podcast

# ------------------------------------------------------------------- sound --


def channels_of(wav):
    out = run(["ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries", "stream=channels",
               "-of", "csv=p=0", wav]).stdout.strip()
    return int(out or 1)


def tonal_hum_db(x):
    """How far the strongest mains-like line (50/60 Hz and harmonics) stands
    above the spectrum around it. Broad low rumble is not hum; a line is."""
    n = min(len(x), SR * 8)
    spec = 20 * np.log10(np.abs(np.fft.rfft(x[:n] * np.hanning(n))) + 1e-9)
    per_hz = n / SR
    out = []
    for hz in (50, 60, 100, 120, 150, 180):
        k = int(hz * per_hz)
        w = int(10 * per_hz)
        out.append(spec[k - int(per_hz): k + int(per_hz) + 1].max() - np.median(spec[k - w: k + w]))
    return float(max(out))


TONAL = ("card_pop", "notification", "phone_ring")


def name_is_tonal(wav):
    return any(Path(wav).name.startswith(t + "-") for t in TONAL)


def analyse_sfx(wav, cfg):
    x = load(wav)
    xs = load(wav, mono=False)
    db = env_db(x)
    top = float(db.max())
    on = db > top - 30
    idx = np.where(on)[0]
    active = (idx[-1] - idx[0] + 1) * 0.01 if len(idx) else 0.0
    # onsets: rises of 12 dB within 30 ms into the loud part, 60 ms apart
    onsets, last = 0, -10
    for i in range(3, len(db)):
        if db[i] > top - 25 and db[i] - db[i - 3] > 12 and i - last > 6:
            onsets += 1
            last = i
    m = {"duration": round(len(x) / SR, 2), "active": round(active, 2), "onsets": onsets,
         "peak": round(20 * np.log10(np.max(np.abs(xs)) + 1e-9), 1),
         "first": round(idx[0] * 0.01, 2) if len(idx) else 0}
    if cfg["kind"] == "oneshot" and len(idx):
        seg = x[int(idx[0] * 0.01 * SR): int((idx[-1] + 1) * 0.01 * SR)]
        m["crest_db"] = round(20 * np.log10(np.max(np.abs(seg)) / (np.sqrt(np.mean(seg ** 2)) + 1e-12)), 1)
    sec = env_db(x, hop=0.5)
    sec = sec[sec > -90]
    m["steadiness_db"] = round(float(np.std(sec)), 1) if len(sec) > 2 else 0.0
    if cfg["kind"] == "loop":
        n = int(0.05 * SR)
        a, b = x[:n], x[-n:]
        m["seam_db"] = round(abs(10 * np.log10((np.mean(a ** 2) + 1e-12) / (np.mean(b ** 2) + 1e-12))), 1)
        m["seam_jump"] = round(float(abs(x[0] - x[-1]) / (np.sqrt(np.mean(x ** 2)) + 1e-9)), 2)
        m["hum_line_db"] = round(tonal_hum_db(x), 1)
    if name_is_tonal(wav):
        seg = x[int(idx[0] * 0.01 * SR): int((idx[-1] + 1) * 0.01 * SR)] if len(idx) else x
        if len(seg) > 1024:
            spec = np.abs(np.fft.rfft(seg * np.hanning(len(seg)))) + 1e-9
            band = spec[int(200 * len(seg) / SR): int(12000 * len(seg) / SR)]
            m["flatness"] = round(float(np.exp(np.mean(np.log(band))) / np.mean(band)), 3)  # 0 tonal .. 1 noise
            f = np.fft.rfftfreq(len(seg), 1 / SR)
            m["centroid_hz"] = int(np.sum(f * spec) / np.sum(spec))
    if cfg["kind"] == "timed" and len(db) > 60:
        e = db - db.mean()
        ac = np.correlate(e, e, "full")[len(e) - 1:]
        ac = ac / (ac[0] + 1e-12)
        lag = 30 + int(np.argmax(ac[30:min(len(ac), 250)]))
        m["repeat_s"], m["repeat_strength"] = round(lag * 0.01, 2), round(float(ac[lag]), 2)
    return m


def score_sfx(name, cfg, m):
    s, why = 0.0, []
    if m["peak"] < (-55 if cfg["kind"] == "loop" else -30):  # a failed generation
        return -50.0, ["near silent"]
    if m["peak"] > -0.1:
        s -= 2
        why.append("clipped")
    if "flatness" in m:  # chimes and rings should ring, not hiss
        s -= 4 * m["flatness"]
        if m["flatness"] > 0.3:
            why.append("noisy for a tone")
    if cfg["kind"] == "oneshot":
        allowed = 2 if name == "lock_click" else 1  # a latch may click-clack
        if m["onsets"] > allowed:
            s -= 3 * (m["onsets"] - allowed)
            why.append(f"{m['onsets']} hits")
        if m["active"] > cfg["max_len"]:
            s -= (m["active"] - cfg["max_len"]) * 10
            why.append("long")
        if name == "ui_tap":  # the softer of the two: a blunter transient than the click
            s -= 0.1 * max(0.0, m.get("crest_db", 0) - 10)
    elif name == "key_typing":
        rate = m["onsets"] / max(m["active"], 0.5)
        m["keys_per_s"] = round(rate, 1)
        if not 3 <= rate <= 12:
            s -= 4
            why.append("odd typing rate")
        s -= 0.5 * m["steadiness_db"]  # quiet and consistent
        if m["steadiness_db"] > 2:
            why.append("uneven")
    elif name == "phone_ring":
        if m["active"] < 2.5:
            s -= 4
            why.append("short")
        s += 2 * m.get("repeat_strength", 0)  # a ring repeats its phrase
    elif cfg["kind"] == "timed":
        s -= abs(m["active"] - cfg["dur"]) * 3
        if m["onsets"] > 1:
            s -= 1.5 * (m["onsets"] - 1)
            why.append("hits inside")
    else:  # loop beds: steady, seamless, no hum line
        s -= max(0.0, m["steadiness_db"] - 2.5)
        s -= m.get("seam_db", 0) * 0.5
        if m.get("hum_line_db", 0) > 14:
            s -= 3
            why.append("hum")
        if m["steadiness_db"] > 4:
            why.append("uneven")
    return round(s, 2), why or ["clean"]


def highpass_loop(src, dst, ch, hz=90):
    """High-pass a loop without breaking its seam: filter three copies end to
    end and keep the middle one, so the filter has no start-up at the joins."""
    xs = load(src, mono=False).reshape(-1, ch)
    n = len(xs)
    raw = WORK / f"{Path(dst).stem}.x3.f32"
    raw.write_bytes(np.tile(xs, (3, 1)).astype(np.float32).tobytes())
    run(["ffmpeg", "-y", "-v", "error", "-f", "f32le", "-ar", SR, "-ac", ch, "-i", raw, "-af",
         f"highpass=f={hz}:poles=2,highpass=f={hz}:poles=2,atrim=start_sample={n}:end_sample={2 * n}",
         "-ar", SR, "-ac", ch, "-c:a", "pcm_f32le", dst])
    raw.unlink()


def process_sfx(name, cfg, wav, m):
    WORK.mkdir(parents=True, exist_ok=True)
    x = load(wav)
    db = env_db(x)
    top = float(db.max())
    ch = channels_of(wav)
    tmp = WORK / f"sfx_{name}.cut.wav"
    if cfg["kind"] == "loop":
        highpass_loop(wav, tmp, ch)  # rumble and mains lines out; beds sit under speech
    else:
        loud = np.where(db > top - 40)[0]
        start = max(0.0, loud[0] * 0.01 - (0.005 if cfg["kind"] == "oneshot" else 0.01))
        if cfg["kind"] == "oneshot":
            # end where the main event's decay first falls 45 dB under its top,
            # so a stray later tick is not kept
            main_end = np.where(db > top - 30)[0][-1]
            k = main_end
            while k + 1 < len(db) and db[k + 1] > top - 45:
                k += 1
            end = min(len(x) / SR, (k + 1) * 0.01 + 0.03, start + cfg["max_len"] + 0.15)
            fo = 0.03
        else:
            tail = np.where(db > top - 50)[0]
            end = min(len(x) / SR, (tail[-1] + 1) * 0.01 + 0.05)
            fo = 0.08
        cut(wav, tmp, start, end, fade_in=0.002, fade_out=min(fo, (end - start) / 3), channels=ch)
    dst = SFX_DIR / f"{name}.wav"
    tp = SFX_TP_ONESHOT if cfg["kind"] == "oneshot" else SFX_TP
    level = normalize_sfx(tmp, dst, cfg["lufs"], ch, tp)
    out = {"file": f"sfx/{name}.wav", "duration": round(duration(dst), 3), "kind": cfg["kind"],
           "loop": cfg["kind"] == "loop", "channels": ch, **level}
    if cfg["kind"] == "loop":
        out["note"] = "seamless loop; 90 Hz high-pass applied circularly"
    return out


def do_sfx(picks, report):
    print("sound: generating", flush=True)
    jobs = [(n, c, v) for n, c in SFX.items() for v in range(SFX_VARIANTS)]
    with ThreadPoolExecutor(3) as ex:
        wavs = list(ex.map(lambda j: sound(*j), jobs))
    by = {}
    for (n, c, v), w in zip(jobs, wavs):
        by.setdefault(n, []).append((v, w))
    out = {}
    for name, cfg in SFX.items():
        vs = []

        def judge(v, w):
            m = analyse_sfx(w, cfg)
            sc, why = score_sfx(name, cfg, m)
            vs.append({"variant": v, "score": sc, "why": why, "cache": w.name, "wav": w, **m})

        for v, w in by[name]:
            judge(v, w)
        # a failed (silent) generation does not count as a choice: make more
        v = SFX_VARIANTS
        while sum(x["score"] > -50 for x in vs) < SFX_VARIANTS and v < SFX_VARIANTS + 3:
            judge(v, sound(name, cfg, v))
            v += 1
        forced = picks.get("sfx", {}).get(name)
        best = next((x for x in vs if x["variant"] == forced), None) if forced is not None else None
        reason = f"pinned in {PICKS_FILE.name}" if best else "best score"
        best = best or max(vs, key=lambda x: x["score"])
        out[name] = process_sfx(name, cfg, best["wav"], best)
        out[name]["variant"] = best["variant"]
        report["sfx"][name] = {"prompt": cfg["prompt"], "chosen": best["variant"], "reason": reason,
                               "variants": [{k: v for k, v in x.items() if k != "wav"} for x in vs],
                               "output": out[name]}
        print(f"  {name}: variant {best['variant']} ({best['score']}, {', '.join(best['why'])}) "
              f"{out[name]['duration']} s {out[name]['lufs']} LUFS", flush=True)
    return out

# -------------------------------------------------------------------- main --


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", choices=["vo", "sfx"])
    args = ap.parse_args()
    picks = json.loads(PICKS_FILE.read_text()) if PICKS_FILE.exists() else {}
    VO_DIR.mkdir(parents=True, exist_ok=True)
    SFX_DIR.mkdir(parents=True, exist_ok=True)
    mpath = OUT / "manifest.json"
    rpath = OUT / "takes.json"
    manifest = json.loads(mpath.read_text()) if mpath.exists() else {}
    report = json.loads(rpath.read_text()) if rpath.exists() else {}
    report.setdefault("vo", {})
    report.setdefault("sfx", {})
    if args.only in (None, "vo"):
        manifest["vo"], manifest["podcast"] = do_vo(picks, report)
    if args.only in (None, "sfx"):
        manifest["sfx"] = do_sfx(picks, report)
    manifest["about"] = {
        "made_by": "scripts/audio.py (ElevenLabs)", "sample_rate": SR,
        "dialogue": f"mono, trimmed to {int(EDGE * 1000)} ms of silence each end, {VO_LUFS:.0f} LUFS integrated "
                    f"(two-pass loudnorm, linear), true peak <= {VO_TP} dBTP",
        "phone_file": "300-3400 Hz band, light compression, same loudness",
        "words_file": "{text, words:[{word,start,end}], duration}; seconds into the trimmed file",
        "sfx": "trimmed one-shots and timed sounds, whole loops; loudness per sound in lufs (one-shots measured "
               "over the 400 ms block that holds them, peak-capped at -3 dBTP so a sharp click may sit below its "
               "target); others true peak <= -1 dBTP",
        "voices": {k: v["name"] for k, v in VOICES.items()},
    }
    mpath.write_text(json.dumps(manifest, indent=1, ensure_ascii=False) + "\n")
    rpath.write_text(json.dumps(report, indent=1, ensure_ascii=False, default=str) + "\n")
    print(f"wrote {mpath.relative_to(ROOT)} and {rpath.relative_to(ROOT)}", flush=True)


if __name__ == "__main__":
    main()
