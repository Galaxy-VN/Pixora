"""Original synthesized score + sound design for the Pixora film (no third-party audio)."""
import numpy as np, wave, sys
from pathlib import Path

SR = 48000
DUR = 30.0
N = int(SR * DUR)
BEAT = 0.625
EIGHTH = BEAT / 2
rng = np.random.default_rng(7)

def midi(n):
    return 440.0 * 2 ** ((n - 69) / 12)

# pitch helpers
D2, E2, Fs2, G2, A2, B2 = 38, 40, 42, 43, 45, 47
D3, E3, Fs3, G3, A3, B3 = 50, 52, 54, 55, 57, 59
Ds4, E4, Fs4, G4, A4, B4, C5, D5, E5, Fs5, A5, B5, D6, Fs6, A6 = 63, 64, 66, 67, 69, 71, 72, 74, 76, 78, 81, 83, 86, 90, 93
Cs4 = 61
C6 = 84

def add(buf, t0, sig, gain=1.0, pan=0.0):
    """Add mono sig to stereo buf at t0 seconds. pan -1..1."""
    i0 = int(round(t0 * SR))
    if i0 >= N: return
    if i0 < 0:
        sig = sig[-i0:]; i0 = 0
    n = min(len(sig), N - i0)
    if n <= 0: return
    s = sig[:n] * gain
    l = np.cos((pan + 1) * np.pi / 4)
    r = np.sin((pan + 1) * np.pi / 4)
    buf[0, i0:i0 + n] += s * l
    buf[1, i0:i0 + n] += s * r

def env_attack_release(n, a, r, sr=SR):
    e = np.ones(n, dtype=np.float32)
    na = min(int(a * sr), n); nr = min(int(r * sr), n)
    if na > 0: e[:na] *= np.sin(np.linspace(0, np.pi / 2, na)) ** 2
    if nr > 0: e[-nr:] *= np.cos(np.linspace(0, np.pi / 2, nr)) ** 2
    return e

def pad_note(freq, dur, gain=0.08, bright=1.0):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    sig = np.zeros(n, dtype=np.float32)
    for det, pan_shift in ((-4, -1), (4, 1)):
        f = freq * 2 ** (det / 1200)
        ph = rng.uniform(0, 6.28)
        sig += np.sin(2 * np.pi * f * t + ph)
        sig += 0.32 * bright * np.sin(2 * np.pi * 2 * f * t + ph * 1.3)
        sig += 0.10 * bright * np.sin(2 * np.pi * 3 * f * t + ph * 0.7)
    lfo = 1 + 0.07 * np.sin(2 * np.pi * 0.13 * t + rng.uniform(0, 6.28))
    e = env_attack_release(n, 0.45, 0.5)
    return sig * lfo * e * gain / 2

def pluck(freq, dur=0.55, decay=0.22, bright=1.0):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    sig = np.sin(2 * np.pi * freq * t)
    sig += 0.32 * bright * np.sin(2 * np.pi * 2 * freq * t) * np.exp(-t / (decay * 0.5))
    sig += 0.12 * bright * np.sin(2 * np.pi * 3 * freq * t) * np.exp(-t / (decay * 0.3))
    amp = (1 - np.exp(-t / 0.004)) * np.exp(-t / decay)
    return sig * amp

def bell(freq, dur=3.0, decay=1.6, gain=0.12):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    mod = np.sin(2 * np.pi * freq * 2.76 * t) * 1.8 * np.exp(-t / 0.35)
    sig = np.sin(2 * np.pi * freq * t + mod)
    sig += 0.35 * np.sin(2 * np.pi * freq * 2.0 * t) * np.exp(-t / (decay * 0.5))
    amp = (1 - np.exp(-t / 0.003)) * np.exp(-t / decay)
    return sig * amp * gain

def kick(dur=0.42, gain=0.5, f0=120, f1=44, decay=0.16):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    freq = f1 + (f0 - f1) * np.exp(-t / 0.045)
    phase = 2 * np.pi * np.cumsum(freq) / SR
    sig = np.sin(phase) * np.exp(-t / decay)
    sig += 0.25 * rng.standard_normal(n) * np.exp(-t / 0.003)
    return sig * gain

def tick(gain=0.2, color=1.0):
    n = int(0.05 * SR)
    t = np.arange(n, dtype=np.float32) / SR
    noise = rng.standard_normal(n) * np.exp(-t / 0.006)
    tone = np.sin(2 * np.pi * 2400 * color * t) * np.exp(-t / 0.012)
    return (noise * 0.5 + tone * 0.6) * gain

def noise_sweep(dur, f_start, f_end, gain=0.15, bands=7, curve=1.0):
    """Soft band-swept noise: crossfade between static FFT band noises."""
    n = int(dur * SR)
    white = rng.standard_normal(n).astype(np.float32)
    spec = np.fft.rfft(white)
    freqs = np.fft.rfftfreq(n, 1 / SR)
    out = np.zeros(n, dtype=np.float32)
    t = np.linspace(0, 1, n) ** curve
    centers = np.geomspace(f_start, f_end, bands)
    for k, fc in enumerate(centers):
        lo, hi = fc / 1.35, fc * 1.35
        m = ((freqs >= lo) & (freqs <= hi)).astype(np.float32)
        band = np.fft.irfft(spec * m, n).astype(np.float32)
        # triangular weight over sweep position
        pos = k / (bands - 1)
        w = np.clip(1 - np.abs(t - pos) * bands * 1.2, 0, 1) ** 2
        out += band * w
    env = np.sin(np.linspace(0, np.pi, n)) ** 1.6
    out *= env * gain
    return out

G5 = 79
mix = np.zeros((2, N), dtype=np.float32)


def sub_swell(freq, dur, gain=0.2):
    """Breathing sub tone for the suspended diorama passage."""
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    sig = np.sin(2 * np.pi * freq * t) + 0.18 * np.sin(2 * np.pi * freq * 2 * t + 0.6)
    env = np.sin(np.linspace(0, np.pi, n)) ** 1.35
    return sig * env * gain


def soft_clap(gain=0.1):
    n = int(0.18 * SR)
    t = np.arange(n, dtype=np.float32) / SR
    return (rng.standard_normal(n) * np.exp(-t / 0.035) * 0.5 + np.sin(2 * np.pi * 190 * t) * np.exp(-t / 0.05) * 0.5) * gain


# ---------------- Pads / harmony ----------------
# A opening (D) -> B viewer (Bm) -> C culling (G) -> D play (A) -> diorama (F#m7/A)
# -> saved frame build (G) -> finale ring (D). 30.0 s at 96 BPM = 48 beats.
sections = [
    (0.0, 4.375, [D3, A3, Cs4, E4, Fs4], 0.062),
    (4.375, 8.75, [B2, Fs3, A3, Ds4, Cs4], 0.062),
    (8.75, 13.125, [G2, D3, B3, Fs4, A4], 0.064),
    (13.125, 16.40, [A2, E3, G3, B3, Cs4], 0.060),
    (16.25, 20.0, [Fs3, A3, Cs4, E4, A4], 0.048),
    (20.0, 23.75, [G2, D3, B3, E4, G4], 0.058),
    (23.75, 30.0, [D3, A3, E4, Fs4, A4, D5], 0.056),
]
for s0, s1, notes, g in sections:
    dur = s1 - s0
    for i, m in enumerate(notes):
        pan = ((i % 3) - 1) * 0.35
        bright = 0.9 if s0 in (16.25, 23.75) else 1.0
        add(mix, s0, pad_note(midi(m), dur + (0.55 if s0 == 23.75 else 0.25), gain=g, bright=bright), 1.0, pan)
# warm low drones under each world
for s0, dur, m, g in [(0.0, 4.5, D2, .05), (4.375, 4.5, B2, .045), (8.75, 4.5, G2, .045),
                      (13.125, 3.5, A2, .05), (16.44, 3.6, D2, .045), (20.0, 4.0, G2, .045),
                      (23.75, 6.25, D2, .042)]:
    add(mix, s0, pad_note(midi(m), dur + 0.2, gain=g, bright=0.5), 1.0, 0.0)

# ---------------- Bass ----------------
def bass_note(freq, dur, gain=0.34):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    sig = np.sin(2 * np.pi * freq * t) + 0.22 * np.tanh(3 * np.sin(2 * np.pi * freq * 2 * t))
    env = (1 - np.exp(-t / 0.008)) * np.exp(-t / (dur * 0.55))
    env *= np.clip((dur - t) / 0.03, 0, 1)
    return sig * env * gain


# B: quarter pulse around B
add(mix, 4.375, bass_note(midi(B2) / 2, 0.55, 0.34))
for b in range(1, 7):
    tt = 4.375 + b * BEAT
    if tt < 8.6:
        add(mix, tt, bass_note(midi(B2) / 2 * (1.5 if b % 4 == 3 else 1.0), 0.48, 0.30))
# C: driving eighths on G1
g_bass = midi(G2) / 2
for i in range(14):
    tt = 8.75 + i * EIGHTH
    if tt >= 13.0: break
    g = 0.36 if i % 2 == 0 else 0.22
    f = g_bass * (2 if (i % 8 == 6) else 1.0)
    add(mix, tt, bass_note(f, 0.26, g))
# D: confident A pulse for play, breath under the diorama, G climb for the saved frame
for tt, dur, g in [(13.125, 1.0, .34), (13.75, 0.5, .24), (14.375, 0.85, .30), (15.0, 0.5, .34), (15.625, 0.5, .22)]:
    add(mix, tt, bass_note(midi(A2) / 2, dur, g))
add(mix, 16.48, sub_swell(midi(D2), 3.25, 0.18))
for i, tt in enumerate(np.arange(20.0, 23.75, BEAT)):
    add(mix, tt, bass_note(g_bass * (2 if i == 5 else 1.0), 0.52, 0.24 + 0.020 * i))
# E: tonic D under the ring, gentle pulse that breathes with the orbit
for i, tt in enumerate([24.375, 25.0, 25.625, 26.25, 26.875, 27.5, 28.125]):
    f = midi(A2) / 2 if i in (1, 4) else midi(D2)
    add(mix, tt, bass_note(f, 0.52, 0.235))
add(mix, 28.75, bass_note(midi(D2), 1.6, 0.30))

# ---------------- Drums ----------------
# B: soft kicks on 1 and 3
for tt in [4.375, 5.625, 6.875, 7.5]:
    add(mix, tt, kick(gain=0.34, decay=0.14), 1.0, 0.0)
# C: 4-on-floor + driving pickup
for i, tt in enumerate(np.arange(8.75, 12.9, BEAT)):
    add(mix, tt, kick(gain=0.42 if i % 2 == 0 else 0.34, decay=0.13), 1.0, 0.0)
add(mix, 12.8125, kick(gain=0.3, decay=0.1))
for tt in [9.375, 10.625, 11.875, 12.5]:
    add(mix, tt, soft_clap(0.15), 1.0, 0.05)
# D1: play, sway, controls peel
for i, tt in enumerate([13.125, 13.75, 14.375, 15.0, 15.625]):
    add(mix, tt, kick(gain=0.34 if i % 2 == 0 else 0.25, decay=0.18, f0=108, f1=42), 1.0, 0.0)
# D3: return of controls, cursor, saved frame and the run into the ring
for i, tt in enumerate(np.arange(20.0, 23.75, BEAT)):
    add(mix, tt, kick(gain=0.25 + 0.022 * i, decay=0.16, f0=106, f1=42), 1.0, 0.0)
for k, tt in enumerate([20.625, 21.875, 23.125]):
    add(mix, tt, soft_clap(0.075 + 0.02 * k), 1.0, -0.05 + 0.05 * k)
add(mix, 23.4375, kick(gain=0.22, decay=0.1, f0=118, f1=50))
# E: heartbeat thumps under the orbit; final cadence at 28.75
for i, tt in enumerate(np.arange(23.75, 28.76, BEAT)):
    if i in (2, 5):
        continue
    add(mix, tt, kick(gain=0.34 if i in (0, 8) else 0.235, decay=0.24 if i == 8 else 0.17, f0=100, f1=40), 1.0, 0.0)

# hats: offbeats in C, light ticks in D1, then a soft shimmer through the build and E
for i in range(28):
    tt = 8.75 + i * 0.15625
    if 13.0 <= tt < 13.125: break
    gain = 0.055 if i % 2 == 1 else 0.03
    n = int(0.04 * SR); t = np.arange(n) / SR
    h = rng.standard_normal(n) * np.exp(-t / 0.012)
    h = np.diff(h, prepend=0)
    add(mix, tt, h, gain, 0.35 if i % 2 else -0.25)
for i, tt in enumerate(np.arange(13.125, 15.7, EIGHTH)):
    n = int(0.05 * SR); t = np.arange(n) / SR
    h = np.diff(rng.standard_normal(n) * np.exp(-t / 0.015), prepend=0)
    add(mix, tt, h, 0.026 if i % 2 else 0.014, 0.3 if i % 2 else -0.3)
for i, tt in enumerate(np.arange(20.0, 23.75, EIGHTH)):
    n = int(0.045 * SR); t = np.arange(n) / SR
    h = np.diff(rng.standard_normal(n) * np.exp(-t / 0.012), prepend=0)
    add(mix, tt, h, 0.022 + 0.0012 * i if i % 2 else 0.012, 0.32 if i % 2 else -0.3)
for i, tt in enumerate(np.arange(24.375, 29.1, EIGHTH)):
    n = int(0.045 * SR); t = np.arange(n) / SR
    h = np.diff(rng.standard_normal(n) * np.exp(-t / 0.014), prepend=0)
    fade = min(1.0, max(0.0, (29.2 - tt) / 0.5))
    add(mix, tt, h, (0.027 if i % 2 else 0.012) * fade, 0.34 if i % 2 else -0.3)

# ---------------- Arpeggio / pluck ----------------
# A: sparse sparkle opening
arp = [(1.25, D5, .16), (1.5625, Fs5, .13), (1.875, A5, .14), (2.1875, E5, .12),
       (2.5, Fs5, .14), (2.8125, A5, .12), (3.125, D6, .13), (3.4375, A5, .11),
       (3.75, Fs5, .10), (4.0625, E5, .09)]
for tt, m, g in arp:
    add(mix, tt, pluck(midi(m), 0.8, 0.3), g, 0.25 if int(tt * 100) % 2 else -0.25)
# B: gentle eighths on Bm
pat_b = [B4, Ds4, Fs4, A4, B4, Fs4, Ds4, A4]
for i, tt in enumerate(np.arange(4.375, 8.70, EIGHTH)):
    m = pat_b[i % len(pat_b)]
    add(mix, tt, pluck(midi(m), 0.5, 0.18), 0.09, 0.3 if i % 2 else -0.3)
# B: sparkle rising for the zoom at 4.98
for i, m in enumerate([D5, E5, Fs5, A5, B5, D6]):
    add(mix, 4.98 + i * 0.117, pluck(midi(m), 0.8, 0.3, bright=1.2), 0.07, -0.4 + i * 0.16)
# B: descending sparkle for zoom out 7.65
for i, m in enumerate([D6, B5, A5, Fs5, E5]):
    add(mix, 7.65 + i * 0.125, pluck(midi(m), 0.7, 0.25), 0.045, 0.3 - i * 0.14)
# C: brighter driving arp on G
pat_c = [G4, B4, D5, Fs5, A5, Fs5, D5, B4]
for i, tt in enumerate(np.arange(8.75, 13.0, EIGHTH)):
    m = pat_c[i % len(pat_c)]
    g = 0.085 if i % 4 else 0.10
    add(mix, tt, pluck(midi(m), 0.42, 0.15, bright=1.15), g, 0.3 if i % 2 else -0.3)
# D1: warm bell tones over the playing window
for tt, m, g in [(13.75, E5, .08), (14.0625, B4, .06), (14.6875, C5, .07), (15.3125, E5, .075),
                 (15.9375, A4, .05), (16.5625, Fs5, .045)]:
    add(mix, tt, bell(midi(m), 2.0, 1.0, gain=g), 1.0, rng.uniform(-0.4, 0.4))
# D2 diorama: slow rising-and-falling plucked wave over the layered sunset
pat_d2 = [69, 73, 76, 78, 81, 78, 76, 73, 71, 73]      # A4 C#5 E5 F#5 A5 ... B4 C#5
for i, tt in enumerate(np.arange(16.5625, 19.70, EIGHTH)):
    m = pat_d2[i % len(pat_d2)]
    u = i / 9.0
    g = 0.030 + 0.040 * max(0.0, np.sin(np.pi * u)) ** 1.2
    add(mix, tt, pluck(midi(m), 0.75, 0.36, bright=1.1), g, 0.28 if i % 2 else -0.28)
for tt, m, g, pan in [(16.62, 76, .060, -.22), (17.26, 81, .052, .24), (18.02, 73, .042, -.18),
                      (18.70, 78, .044, .2), (19.34, 71, .036, -.2)]:
    add(mix, tt, bell(midi(m), 2.6, 1.35, gain=g), 1.0, pan)
# D3 build: G major arpeggio climbing with the return, shutter and pop
pat_build = [G4, B4, D5, E5, G5, B5, D6, B5]
for i, tt in enumerate(np.arange(20.0, 23.75, EIGHTH)):
    m = pat_build[i % len(pat_build)]
    g = 0.065 + 0.0024 * i
    add(mix, tt, pluck(midi(m), 0.5, 0.18, bright=1.2), g, 0.3 if i % 2 else -0.3)
for tt, m, g in [(20.0, G5, .040), (21.25, B5, .042), (22.5, D6, .046), (23.125, G5, .05)]:
    add(mix, tt, bell(midi(m), 1.8, 1.0, gain=g), 1.0, rng.uniform(-0.28, 0.28))
# E: the ring turns through a D major web of plucks and bells
for tt, m, g, pan in [(23.90, D5, .075, -.1), (24.10, Fs5, .068, .15), (24.30, A5, .058, -.12), (24.52, D6, .050, .1)]:
    add(mix, tt, pluck(midi(m), 1.1, 0.5, bright=1.15), g, pan)
pat_e = [D5, Fs5, A5, D6, A5, Fs5, E5, A5]
for i, tt in enumerate(np.arange(24.72, 28.70, EIGHTH)):
    m = pat_e[i % len(pat_e)]
    g = 0.046 + 0.008 * np.sin(np.pi * i / 12.0)
    add(mix, tt, pluck(midi(m), 0.56, 0.22, bright=1.1), g, 0.34 if i % 2 else -0.34)
for tt, m, g, pan in [(24.02, D5, .050, 0), (24.69, A5, .050, -.2), (25.31, D6, .036, .22),
                      (25.94, Fs5, .038, -.25), (26.56, A5, .042, .25), (27.19, D6, .036, -.2),
                      (27.81, A5, .036, .22), (28.44, Fs5, .034, -.2), (28.75, D5, .082, 0),
                      (28.75, D6, .032, .1), (28.96, A5, .042, -.15)]:
    add(mix, tt, bell(midi(m), 2.8, 1.5, gain=g), 1.0, pan)

# ---------------- Culling key sounds ----------------
events = [(9.0625, 'X'), (9.375, 'P'), (9.6875, 'X'), (10.0, 'P'), (10.3125, 'P')]
for i, (tt, key) in enumerate(events):
    if key == 'P':
        add(mix, tt, tick(0.26, 1.35), 1.0, 0.15)
        add(mix, tt, pluck(midi([A5, D6, Fs5][i % 3]), 0.6, 0.22, bright=1.25), 0.16, 0.1)
    else:
        add(mix, tt, tick(0.24, 0.62), 1.0, -0.15)
        n = int(0.16 * SR); t = np.arange(n) / SR
        thud = np.sin(2 * np.pi * (120 * np.exp(-t / 0.07) + 60) * t) * np.exp(-t / 0.06)
        add(mix, tt, thud, 0.22, -0.1)
for tt, n_stars, base in [(9.375, 5, D6), (10.0, 4, E6 if False else D6), (10.3125, 5, A5)]:
    for k in range(n_stars):
        add(mix, tt + 0.06 + k * 0.042, pluck(midi(base + [0, 2, 4, 7, 9, 12][k]), 0.35, 0.12, bright=1.4), 0.055, 0.3 - k * 0.12)
sw = noise_sweep(0.55, 900, 2600, gain=0.10, bands=5, curve=1.2)
add(mix, 10.75, sw, 1.0, -0.1)
add(mix, 10.82, pluck(midi(Fs5), 0.4, 0.16, bright=1.2), 0.08, 0.2)

# ---------------- Whooshes / transitions ----------------
# opening burst and landing
add(mix, 0.02, noise_sweep(0.9, 500, 4200, gain=0.16, bands=7, curve=0.7), 1.0, -0.15)
add(mix, 0.02, noise_sweep(0.9, 500, 4200, gain=0.12, bands=7, curve=0.7), 1.0, 0.25)
for i, tt in enumerate([0.68, 0.74, 0.80, 0.86, 0.92]):
    add(mix, tt, tick(0.05, 1.0 + i * 0.1), 1.0, -0.4 + i * 0.2)
add(mix, 0.95, kick(gain=0.22, decay=0.22, f0=90, f1=42), 1.0, 0.0)
# click to select, then the photo lifts out of the grid into the viewer
add(mix, 2.18, tick(0.14, 1.05), 1.0, 0.05)
add(mix, 2.18, pluck(midi(Ds4), 0.25, 0.08, bright=1.1), 0.05, 0.0)
add(mix, 2.55, noise_sweep(1.75, 520, 4800, gain=0.13, bands=6, curve=1.5), 1.0, 0.1)
add(mix, 4.375, tick(0.10, 1.1), 1.0, 0.0)
add(mix, 4.375, bell(midi(A5), 1.4, 0.6, gain=0.045), 1.0, -0.1)
# pan across the zoomed photo
add(mix, 5.82, noise_sweep(0.72, 2800, 900, gain=0.045, bands=4, curve=0.9), 1.0, -0.2)
add(mix, 7.55, noise_sweep(0.55, 3200, 900, gain=0.06, bands=4), 1.0, 0.0)
# into culling 8.75
add(mix, 8.62, noise_sweep(0.4, 1200, 4200, gain=0.10, bands=4), 1.0, -0.2)
# to video 13.125 and window landing
add(mix, 12.95, noise_sweep(0.6, 600, 3600, gain=0.12, bands=5, curve=1.2), 1.0, 0.15)
add(mix, 13.125, tick(0.10, 1.15), 1.0, 0.0)
add(mix, 13.125, bell(midi(A5), 1.6, 0.75, gain=0.042), 1.0, -0.12)
# controls retract + picture peels to full bleed at 15.0
add(mix, 14.92, noise_sweep(0.72, 3200, 500, gain=0.14, bands=6, curve=0.8), 1.0, -0.3)
add(mix, 15.04, noise_sweep(0.7, 500, 2800, gain=0.10, bands=5, curve=1.0), 1.0, 0.3)
add(mix, 15.0, kick(gain=0.22, decay=0.3, f0=75, f1=36), 1.0, 0.0)
# diorama: three paper-cut planes open in depth
add(mix, 16.30, noise_sweep(1.05, 420, 3600, gain=0.105, bands=6, curve=0.7), 1.0, -0.2)
add(mix, 16.38, noise_sweep(1.20, 480, 4200, gain=0.080, bands=6, curve=0.7), 1.0, 0.25)
add(mix, 16.46, bell(midi(D6), 2.8, 1.4, gain=0.050), 1.0, -0.08)
add(mix, 16.46, bell(midi(A5), 2.6, 1.3, gain=0.042), 1.0, 0.12)
add(mix, 17.30, noise_sweep(1.15, 700, 2400, gain=0.040, bands=5, curve=1.0), 1.0, 0.32)
add(mix, 18.05, noise_sweep(1.25, 2400, 700, gain=0.040, bands=5, curve=1.0), 1.0, -0.32)
add(mix, 19.32, noise_sweep(0.72, 500, 3200, gain=0.085, bands=5, curve=1.2), 1.0, 0.05)
# controls return at 20.0
add(mix, 20.0, tick(0.10, 1.1), 1.0, 0.0)
add(mix, 20.14, noise_sweep(0.42, 2600, 700, gain=0.060, bands=5, curve=0.9), 1.0, -0.2)
# cursor click + shutter save at 21.40
add(mix, 21.40, tick(0.12, 1.5), 1.0, 0.08)
add(mix, 21.40, pluck(midi(A5), 0.25, 0.07, bright=1.2), 0.055, 0.06)
add(mix, 21.448, tick(0.085, 0.82), 1.0, -0.04)
n_cl = int(0.06 * SR); t_cl = np.arange(n_cl) / SR
shutter_tail = rng.standard_normal(n_cl) * np.exp(-t_cl / 0.012)
add(mix, 21.452, np.diff(shutter_tail, prepend=0), 0.11, -0.03)
# the saved frame pops out and grows through the room
add(mix, 21.42, noise_sweep(0.58, 420, 3400, gain=0.085, bands=5, curve=1.35), 1.0, 0.08)
add(mix, 21.52, pluck(midi(D5), 1.1, 0.5, bright=1.15), 0.050, -0.08)
add(mix, 21.80, bell(midi(A5), 2.2, 1.1, gain=0.038), 1.0, 0.15)
# lock-in run into the ring
add(mix, 22.90, noise_sweep(0.98, 350, 4200, gain=0.12, bands=6, curve=1.4), 1.0, 0.05)
add(mix, 23.28, bell(midi(D6), 1.7, 0.9, gain=0.034), 1.0, -0.12)
# finale bloom
add(mix, 23.74, noise_sweep(1.15, 480, 4800, gain=0.105, bands=6, curve=0.65), 1.0, -0.15)
add(mix, 23.76, noise_sweep(1.15, 520, 5000, gain=0.080, bands=6, curve=0.65), 1.0, 0.2)
add(mix, 23.75, tick(0.105, 1.2), 1.0, -0.05)
# the ring turns: airy rotation with bell chimes laid on the orbit
add(mix, 24.15, noise_sweep(2.4, 700, 2500, gain=0.042, bands=6, curve=0.95), 1.0, -0.32)
add(mix, 24.15, noise_sweep(2.4, 2500, 700, gain=0.038, bands=6, curve=0.95), 1.0, 0.32)
add(mix, 27.0, noise_sweep(1.6, 800, 3000, gain=0.038, bands=6, curve=1.0), 1.0, 0.26)
# final cadence at 28.75, then a short settling shimmer
add(mix, 28.75, noise_sweep(0.70, 2400, 6200, gain=0.060, bands=5, curve=0.75), 1.0, 0.12)
for k, (tt, m) in enumerate([(29.14, D6), (29.32, A5), (29.50, Fs5)]):
    add(mix, tt, pluck(midi(m), 0.6, 0.3, bright=1.1), 0.030, 0.25 - k * 0.2)

# ---------------- Master ----------------
peak = np.max(np.abs(mix))
print("pre-master peak", peak, "rms", np.sqrt(np.mean(mix ** 2)))
fade_in = int(0.008 * SR); mix[:, :fade_in] *= np.linspace(0, 1, fade_in) ** 2
fade = int(0.72 * SR); mix[:, -fade:] *= np.cos(np.linspace(0, np.pi / 2, fade)) ** 2
drive = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
mix = np.tanh(mix * drive * 1.25) / 1.25 if drive != 1.0 else mix
out = Path(sys.argv[1] if len(sys.argv) > 1 else "film/work/audio/score_raw.wav")
out.parent.mkdir(parents=True, exist_ok=True)
data = (np.clip(mix, -1, 1).T * 32767).astype(np.int16)
with wave.open(str(out), "wb") as w:
    w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR); w.writeframes(data.tobytes())
print("wrote", out, "peak", np.max(np.abs(mix)))
