"""Run: python -I tools/resample-check.py   (needs numpy and scipy; build audio-lab first: cargo build --release -p audio-lab)

Independent check: our export resampler against scipy's polyphase resampler with a long Kaiser filter, on a sweep.

For each conversion the same 44.1 or 48 kHz sweep is converted by audio-lab (the export path) and by the reference.
The two outputs are compared on the audible band, after aligning them, as the level of their difference
relative to the signal. Two good converters agree to within their own noise, so a small number here means
ours matches an independent high-quality reference.
"""
import os, subprocess, sys
import numpy as np
from scipy.io import wavfile
from fractions import Fraction
from scipy.signal import butter, sosfiltfilt, resample_poly

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LAB = os.path.join(ROOT, "target", "release", "audio-lab.exe")
TMP = os.path.join(os.environ["TEMP"], "vyom_resample_check")
os.makedirs(TMP, exist_ok=True)


def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        print(r.stdout[-500:], r.stderr[-800:])
        raise SystemExit(f"failed: {cmd[:3]}")


def read(path):
    rate, x = wavfile.read(path)
    if x.dtype.kind == "i":
        x = x.astype(np.float64) / np.iinfo(x.dtype).max
    return rate, x.astype(np.float64)


def compare(rin, rout):
    src = os.path.join(TMP, f"sweep_{rin}.wav")
    run([LAB, "signal", "generate", "--kind", "sweep", "--output", src, "--secs", "6", "--rate", str(rin), "--channels", "1", "--force"])
    ours = os.path.join(TMP, f"ours_{rin}_{rout}.wav")
    run([LAB, "render", src, "--mode", "bypass", "--output", ours, "--format", "float32", "--rate", str(rout), "--no-limiter", "--force"])
    # reference: scipy polyphase resampler with a long Kaiser (beta 14) filter, a separate implementation
    _, x = read(src)
    x = x[:, 0] if x.ndim > 1 else x
    f = Fraction(rout, rin)
    ref_y = resample_poly(x, f.numerator, f.denominator, window=("kaiser", 14.0))
    ref = os.path.join(TMP, f"ref_{rin}_{rout}.wav")
    wavfile.write(ref, rout, ref_y.astype(np.float32))
    ro, a = read(ours)
    rr, b = read(ref)
    assert ro == rr == rout, (ro, rr, rout)
    a = a[:, 0] if a.ndim > 1 else a
    b = b[:, 0] if b.ndim > 1 else b
    n = min(len(a), len(b))
    a, b = a[:n], b[:n]
    # audible band only, then align to a fraction of a sample (two correct converters can differ by a fixed delay)
    sos = butter(8, [20.0, 20000.0], btype="band", fs=rout, output="sos")
    fa, fb = sosfiltfilt(sos, a), sosfiltfilt(sos, b)
    N = len(fa)
    Fb = np.fft.rfft(fb)
    freqs = np.fft.rfftfreq(N)

    def shifted(tau):
        return np.fft.irfft(Fb * np.exp(-2j * np.pi * freqs * tau), N)

    seg = slice(N // 10, N - N // 10)

    def cost(tau):
        y = shifted(tau)[seg]
        g = np.dot(fa[seg], y) / np.dot(y, y)  # best gain for this delay
        return float(np.sum((fa[seg] - g * y) ** 2))

    lo, hi = -3.0, 3.0
    for _ in range(60):  # golden-section search on the delay
        m1, m2 = lo + 0.382 * (hi - lo), lo + 0.618 * (hi - lo)
        if cost(m1) < cost(m2):
            hi = m2
        else:
            lo = m1
    best = (lo + hi) / 2
    y = shifted(best)[seg]
    g = np.dot(fa[seg], y) / np.dot(y, y)
    rel = 20 * np.log10(np.sqrt(np.mean((fa[seg] - g * y) ** 2)) / np.sqrt(np.mean(fa[seg] ** 2)))
    gain_db = 20 * np.log10(abs(g))
    best = f"{best:+.3f} smp, gain {gain_db:+.4f} dB"
    return best, rel


print(f"{'conversion':>16}  delay and gain fitted                difference vs reference (dB, audible band)")
worst = -999
for rin, rout in [(44100, 48000), (48000, 44100), (44100, 96000), (96000, 44100), (48000, 96000), (44100, 192000)]:
    lag, rel = compare(rin, rout)
    worst = max(worst, rel)
    print(f"{rin:>7} -> {rout:>6}  {lag}   {rel:7.1f}")
print(f"\nworst: {worst:.1f} dB")
sys.exit(0 if worst < -90 else 1)
