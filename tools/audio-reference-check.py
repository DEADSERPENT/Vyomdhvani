"""Checks what the application writes against references that share no code with it: libsndfile reads the files, ffmpeg measures
loudness and true peak, and the textbook formulas are worked out here with numpy and scipy.

    python tools/audio-reference-check.py prepare <dir> [a folder of songs]
    VYOM_REF_DIR=<dir> cargo test --release -p vyomdhvani-app reference_files -- --ignored
    python tools/audio-reference-check.py check <dir>

Songs are only read, and the copies stay in <dir>. Needs numpy, scipy, soundfile and ffmpeg."""
import glob, json, os, re, subprocess, sys
import numpy as np
import soundfile as sf
from scipy import signal

RATE = 48000
mode, D = sys.argv[1], sys.argv[2]
db = lambda x: 20 * np.log10(np.maximum(np.abs(x), 1e-15))


def prepare():
    os.makedirs(f"{D}/in", exist_ok=True)
    put = lambda n, x: sf.write(f"{D}/in/{n}.wav", np.round(x * 2**23) / 2**23, RATE, subtype="PCM_24")
    x = np.zeros((RATE * 2, 2)); x[RATE // 2] = 0.5
    put("probe_impulse", x)
    # 1 kHz in half-second steps, 3 dB apart
    t = np.arange(RATE // 2) / RATE
    steps = np.concatenate([10 ** (l / 20) * np.sin(2 * np.pi * 1000 * t) for l in range(-48, 0, 3)])
    put("probe_steps", np.stack([steps, steps], 1))
    # a quarter-rate sine sampled off its peaks: true peak is 3 dB above every sample
    n = np.arange(RATE * 3)
    q = 0.7 * np.sin(np.pi / 2 * n + np.pi / 4) * np.minimum(1, np.minimum(n, n[::-1]) / 4800)
    put("probe_intersample", np.stack([q, q], 1))
    t = np.arange(RATE * 4) / RATE
    put("probe_tone", np.stack([0.5 * np.sin(2 * np.pi * 997 * t)] * 2, 1))
    rng = np.random.default_rng(7)
    put("probe_noise", np.clip(rng.normal(0, 0.08, (RATE * 6, 2)), -0.99, 0.99))
    songs = sorted(f for f in glob.glob(f"{sys.argv[3]}/*") if f.lower().endswith((".mp3", ".m4a", ".flac", ".wav"))) if len(sys.argv) > 3 else []
    for i, f in enumerate(songs):
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", "20", "-t", "30", "-i", f, "-ac", "2", "-c:a", "pcm_s24le", f"{D}/in/song{i:02}.wav"], check=True)
    print(len(songs), "songs and 5 probes")


bad = 0
def judge(name, ok, detail):
    global bad
    bad += not ok
    print(f"{'pass' if ok else 'FAIL'}  {name}  ({detail})")


def ebur128(path):
    e = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", path, "-af", "ebur128=peak=true", "-f", "null", "-"], capture_output=True, text=True, encoding="utf-8", errors="replace").stderr.split("Summary:")[-1]
    g = lambda k: float(re.search(k + r":\s+(-?[\d.]+|-inf)", e).group(1))
    return g("I"), g("LRA"), g("Peak")


def rbj(kind, f, gain, q):
    A = 10 ** (gain / 40); w = 2 * np.pi * f / RATE; c = np.cos(w); al = np.sin(w) / (2 * q)
    if kind == "bell":
        return [1 + al * A, -2 * c, 1 - al * A], [1 + al / A, -2 * c, 1 - al / A]
    if kind == "hp":
        return [(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + al, -2 * c, 1 - al]
    s = 1 if kind == "low" else -1; r = 2 * np.sqrt(A) * al
    return ([A * ((A + 1) - s * (A - 1) * c + r), s * 2 * A * ((A - 1) - s * (A + 1) * c), A * ((A + 1) - s * (A - 1) * c - r)],
            [(A + 1) + s * (A - 1) * c + r, -s * 2 * ((A - 1) + s * (A + 1) * c), (A + 1) + s * (A - 1) * c - r])


def check():
    rep = json.load(open(f"{D}/report.json"))
    out = lambda n: sf.read(f"{D}/out/{n}", dtype="float64")[0]
    for path in sorted(glob.glob(f"{D}/in/*.wav")):
        stem = os.path.basename(path)[:-4]; src = sf.read(path, dtype="float64")[0]
        worst = {}
        for f in ("pcm24.0.wav", "flac24.0.flac", "float32.0.wav", "pcm32.0.wav"):
            y = out(f"{stem}.{f}")
            worst[f.split(".")[0]] = np.inf if y.shape != src.shape else np.abs(y - src).max()
        tp = ebur128(path)[2]
        judge(f"{stem}: untouched export is the source, bit for bit", max(worst.values()) == 0, f"source true peak {tp:+.1f} dBTP; worst difference {db(max(worst.values())):.1f} dB" if max(worst.values()) else f"source true peak {tp:+.1f} dBTP")
        e = out(f"{stem}.pcm16.0.wav") - src
        if not max(worst.values()):
            judge(f"{stem}: 16-bit error is dither-sized noise", np.abs(e).max() <= 1.51 / 32768 and abs(e.mean()) < 1e-6, f"rms {db(np.sqrt((e**2).mean())):.1f} dBFS, theory {db(np.sqrt(0.25) / 32768):.1f}")
        r = rep[f"{stem}.float32.0.wav"]
        if r["lufs"] is not None:
            i, lra, p = ebur128(f"{D}/out/{stem}.float32.0.wav")
            judge(f"{stem}: loudness and true peak agree with ffmpeg", abs(i - r["lufs"]) <= 0.1 and abs(p - r["truePeak"]) <= 0.3, f"LUFS {r['lufs']:.2f} / {i}, LRA {r['lra'] or 0:.1f} / {lra}, dBTP {r['truePeak']:.2f} / {p}")

    y = out("probe_impulse.strip-eq.wav")[RATE // 2:, 0] / 0.5
    sos = np.array([np.concatenate(rbj(*b)) / rbj(*b)[1][0] for b in [("hp", 80, 0, np.sqrt(0.5)), ("low", 100, 6, .7), ("bell", 400, -9, 1), ("bell", 2500, 4, 1), ("high", 8000, -5, .7)]])
    f = np.geomspace(20, 20000, 400)
    want = signal.sosfreqz(sos, f, fs=RATE)[1]
    got = signal.freqz(y, 1, f, fs=RATE)[1]
    judge("EQ and low cut follow the RBJ formulas, magnitude and phase", np.abs(db(got / want)).max() < 0.01 and np.abs(np.angle(got / want)).max() < 0.01, f"worst {np.abs(db(got / want)).max():.5f} dB, {np.degrees(np.abs(np.angle(got / want)).max()):.4f} degrees")

    lv = lambda x: [db(np.abs(x[i * RATE // 2 + RATE // 4:(i + 1) * RATE // 2, 0]).max()) for i in range(16)]
    L = np.arange(-48, 0, 3.0); g = np.array(lv(out("probe_steps.strip-comp.wav"))) - L
    o = L + 30; curve = np.where(2 * o < -6, 0, np.where(2 * np.abs(o) <= 6, -.75 * (o + 3) ** 2 / 12, -.75 * o)) + 3
    judge("compressor follows its curve (-30 dB, 4:1, 6 dB knee, +3 dB)", np.abs(g - curve).max() < 0.15, f"worst {np.abs(g - curve).max():.3f} dB")
    g = np.array(lv(out("probe_steps.strip-gate.wav"))) - L
    judge("gate: 20 dB down below its threshold, untouched above", np.abs(g - np.where(L < -31.5, -20, 0)).max() < 0.1, f"worst {np.abs(g - np.where(L < -31.5, -20, 0)).max():.3f} dB")

    # +12 dB into a -3 dBTP limiter. White noise reaching half the sample rate is the worst there is; no record comes near it
    for path in sorted(glob.glob(f"{D}/out/*.strip-limit.wav")):
        n = os.path.basename(path).split(".")[0]; y = sf.read(path, dtype="float64")[0]
        p = db(max(np.abs(signal.resample_poly(y[i:i + 2**19], 16, 1, axis=0)[800:-800]).max() for i in range(0, max(1, len(y) - 4096), 2**19 - 4096)))
        judge(f"limiter holds -3 dBTP on {n}", p <= -3 + (0.2 if n == "probe_noise" else 0), f"{p:.3f} dBTP at 16 times oversampling, ffmpeg {ebur128(path)[2]}")

    src = sf.read(f"{D}/in/probe_noise.wav")[0]
    a = (0.35 + 1) * np.pi / 4; k = 10 ** (-4.5 / 20) * np.sqrt(2)
    for n, m in [("plain", [1, 1]), ("pan", [k * np.cos(a), k * np.sin(a)]), ("balance", [10 ** (-.1), 10 ** (-.1) * .75])]:
        e = out(f"probe_noise.strip-{n}.wav") - src * m
        judge(f"track {n}: exactly the gains the formula gives", db(np.abs(e).max()) < -130, f"worst {db(np.abs(e).max()):.1f} dBFS")

    for r in (44100, 96000):
        y = out(f"probe_tone.float32.{r}.wav")[r:3 * r, 0]; t = np.arange(len(y)) / r
        B = np.stack([np.sin(2 * np.pi * 997 * t), np.cos(2 * np.pi * 997 * t)], 1); c = np.linalg.lstsq(B, y, rcond=None)[0]
        res = db(np.sqrt(((y - B @ c) ** 2).mean()) / (np.hypot(*c) / np.sqrt(2))); lvl = db(np.hypot(*c) / 0.5)
        judge(f"48 to {r / 1000:g} kHz: level kept, nothing added", abs(lvl) < 0.001 and res < -120, f"{lvl:+.5f} dB, distortion and noise {res:.1f} dB")
    print(f"{bad} FAILED" if bad else "all checks passed")
    sys.exit(bool(bad))


prepare() if mode == "prepare" else check()
