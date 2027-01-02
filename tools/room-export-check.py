"""Judges the exports of frontend/scripts/room-real.mjs with libsndfile and numpy: does each channel come from where it was put?
    python tools/room-export-check.py <folder>"""
import sys, numpy as np, soundfile as sf
from scipy.signal import butter, sosfilt
d, bad, R = sys.argv[1], 0, 48000
def check(n, ok, t=""):
    global bad
    print(("pass" if ok else "FAIL"), "", n, f"({t})"); bad += not ok
# the directions of 7.1.4 in the order of the file; the subwoofer has none
AZ = [-30, 30, 0, None, -150, 150, -90, 90, -45, 45, -135, 135]; EL = [0]*8 + [45]*4
V = np.array([[0]*3 if a is None else [np.sin(np.radians(a))*np.cos(np.radians(e)), np.cos(np.radians(a))*np.cos(np.radians(e)), np.sin(np.radians(e))] for a, e in zip(AZ, EL)])
def truth(k, u):
    if k == 2: p = np.array([0, -2+2*u, 2*u])
    else: a = 2*np.pi*(1, -2)[k]*u; p = 2*np.array([np.sin(a), np.cos(a), 0])
    return p/np.linalg.norm(p)
for k in range(3):
    x, sr = sf.read(f"{d}/room-{k}-714.wav"); assert sr == R and x.shape[1] == 12
    src = sf.read(f"{d}/{'abc'[k]}.wav")[0].mean(1); off, lev = [], []
    for s in np.arange(0.25, 11.75, 0.25):
        w = slice(int((s-.02)*R), int((s+.02)*R)); g = np.sqrt((x[w]**2).sum(0))
        if (src[w]**2).mean() < 1e-6: continue
        v = (g[:, None]*V).sum(0); v /= np.linalg.norm(v)
        off.append(np.degrees(np.arccos(np.clip(v @ truth(k, s/12), -1, 1))))
        lev.append(10*np.log10((g**2).sum()/(src[w]**2).sum()))
    check(f"channel {k} over speakers is where it should be", np.median(off) < 4 and max(off) < 12, f"{np.median(off):.1f} degrees off in the middle, {max(off):.1f} at most, {len(off)} places")
    print(f"      level against the song {min(lev):.1f} to {max(lev):.1f} dB; nothing in the subwoofer: {np.abs(x[:,3]).max() == 0}")
# bass reaches both ears alike, so the sides are told by what is above it
x = sosfilt(butter(4, 1500, "high", fs=R, output="sos"), sf.read(f"{d}/room-0-headphones.wav")[0], axis=0)
side = lambda s: 10*np.log10((x[int((s-.5)*R):int((s+.5)*R), 1]**2).sum()/(x[int((s-.5)*R):int((s+.5)*R), 0]**2).sum())
check("on headphones it is at the right ear at 3 s and at the left at 9 s", side(3) > 6 and side(9) < -6, f"{side(3):.1f} and {side(9):.1f} dB")
for n in ("headphones", "714"):
    a = sf.read(f"{d}/room-all-{n}.wav")[0]
    check(f"all of them, {n}: no gaps, nothing wrong", np.isfinite(a).all() and len(a) >= 12*R and max(np.abs(np.diff(a, axis=0)).max(0)) < 1.5, f"{len(a)/R:.1f} s, peak {np.abs(a).max():.2f}")
sys.exit(bad > 0)
