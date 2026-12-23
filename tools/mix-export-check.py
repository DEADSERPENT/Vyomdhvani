"""Judge the Studio mixes that frontend/scripts/mix-export-real.mjs made the application export, with outside tools.
   python tools/mix-export-check.py <folder>      (a.wav and b.wav at 48 kHz, and mix-*.wav / .flac)"""
import re, subprocess, sys
import numpy as np, soundfile as sf
D = sys.argv[1]; bad = 0
def judge(name, ok, note=""):
    global bad; bad += not ok; print(("pass  " if ok else "FAIL  ") + name + (f"  ({note})" if note else ""))
db = lambda x: 20 * np.log10(max(x, 1e-12))
def ebur(p):
    t = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", p, "-af", "ebur128=peak=true", "-f", "null", "-"], capture_output=True, text=True, encoding="utf-8", errors="replace").stderr
    t = t[t.rindex("Summary:"):]; return float(re.search(r"I:\s+(-?[\d.]+)", t)[1]), float(re.search(r"Peak:\s+(-?[\d.]+)", t)[1])
a, ra = sf.read(f"{D}/a.wav", dtype="float64"); b, rb = sf.read(f"{D}/b.wav", dtype="float64")
n = max(len(a), len(b)); want = np.zeros((n, 2)); want[:len(a)] += a; want[:len(b)] += b
y, r = sf.read(f"{D}/mix-float32.wav", dtype="float64")
judge("the mix is the exact sum of its tracks (to the last bit of 32-bit float), from the first frame to the last", r == ra == rb == 48000 and y.shape == want.shape and np.abs(y - want).max() < 6.1e-8, f"{len(y)} frames, worst difference {db(np.abs(y - want).max()):.1f} dBFS, mix peak {db(np.abs(want).max()):+.2f} dBFS")
c, _ = sf.read(f"{D}/mix-pcm24.wav", dtype="int32"); f, _ = sf.read(f"{D}/mix-flac24.flac", dtype="int32")
judge("WAV and FLAC at 24 bits have the same length as the mix", c.shape == f.shape == y.shape)
for p in ("mix-pcm24.wav", "mix-flac24.flac"):
    i, tp = ebur(f"{D}/{p}"); judge(f"{p}: true peak stays under -1 dBTP", tp <= -1.0, f"ffmpeg {tp} dBTP, {i} LUFS")
print("info  mix passes full scale:", bool(np.abs(want).max() > 1)); print("all checks passed" if not bad else f"{bad} FAILED"); sys.exit(bool(bad))
