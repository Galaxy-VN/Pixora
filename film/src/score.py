"""Original synthesized score + sound design for the Pixora film (no third-party audio)."""
import numpy as np, wave, sys
from pathlib import Path

SR = 48000
DUR = 22.5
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

mix = np.zeros((2, N), dtype=np.float32)

# ---------------- Pads / harmony ----------------
sections = [
    (0.0, 4.375, [D3, A3, Cs4, E4, Fs4], 0.062),
    (4.375, 8.75, [B2, Fs3, A3, Ds4, Cs4], 0.062),
    (8.75, 13.125, [G2, D3, B3, Fs4, A4], 0.064),
    (13.125, 17.5, [A2, E3, G3, B3, Cs4], 0.060),
    (17.5, 22.5, [D3, A3, E4, Fs4, A4, D5], 0.050),
]
for s0, s1, notes, g in sections:
    dur = s1 - s0
    for i, m in enumerate(notes):
        pan = ((i % 3) - 1) * 0.35
        # crossfade slightly into neighbours
        add(mix, s0, pad_note(midi(m), dur + 0.25, gain=g, bright=1.0 if s0 < 17.5 else 0.85), 1.0, pan)
# warm low drone D under opening and ending
for s0, dur, m, g in [(0.0, 4.5, D2, .05), (4.375, 4.5, B2, .045), (8.75, 4.5, G2, .045), (13.125, 4.5, A2, .05), (17.5, 5.0, D2, .040)]:
    add(mix, s0, pad_note(midi(m), dur + 0.2, gain=g, bright=0.5), 1.0, 0.0)

# ---------------- Bass ----------------
def bass_note(freq, dur, gain=0.34):
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    sig = np.sin(2 * np.pi * freq * t) + 0.22 * np.tanh(3 * np.sin(2 * np.pi * freq * 2 * t))
    env = (1 - np.exp(-t / 0.008)) * np.exp(-t / (dur * 0.55))
    env *= np.clip((dur - t) / 0.03, 0, 1)
    return sig * env * gain

# B section: quarter pulse on B1-ish (use B2/2 ~ 61.7Hz? keep B2=123 Hz? sub at B1=61.74)
add(mix, 4.375, bass_note(midi(B2) / 2, 0.55, 0.34))
for b in range(1, 7):
    tt = 4.375 + b * BEAT
    if tt < 8.6:
        add(mix, tt, bass_note(midi(B2) / 2 * (1.5 if b % 4 == 3 else 1.0), 0.48, 0.30))
# C section: driving eighths on G1 (49 Hz)
g_bass = midi(G2) / 2
for i in range(14):
    tt = 8.75 + i * EIGHTH
    if tt >= 13.0: break
    g = 0.36 if i % 2 == 0 else 0.22
    f = g_bass * (2 if (i % 8 == 6) else 1.0)
    add(mix, tt, bass_note(f, 0.26, g))
# D section: A1 sub long notes
for tt, dur, g in [(13.125, 1.1, .34), (14.375, 0.9, .3), (15.0, 1.05, .34), (16.25, 0.9, .3)]:
    add(mix, tt, bass_note(midi(A2) / 2 if tt < 16.5 else midi(A2) / 2, dur, g))
# E: final D2
add(mix, 17.5, bass_note(midi(D2), 3.5, 0.26))

# ---------------- Drums ----------------
# B: soft kicks on 1 and 3 of each 4-beat group within 4.375..8.75
for tt in [4.375, 5.625, 6.875, 7.5]:
    add(mix, tt, kick(gain=0.34, decay=0.14), 1.0, 0.0)
# C: 4-on-floor + driving pickup
for i, tt in enumerate(np.arange(8.75, 12.9, BEAT)):
    add(mix, tt, kick(gain=0.42 if i % 2 == 0 else 0.34, decay=0.13), 1.0, 0.0)
add(mix, 12.8125, kick(gain=0.3, decay=0.1))
# soft snare/clap layer in C on beats 2,4
for tt in [9.375, 10.625, 11.875, 12.5]:
    n = int(0.18 * SR); t = np.arange(n) / SR
    clap = (rng.standard_normal(n) * np.exp(-t / 0.035) * 0.5 + np.sin(2 * np.pi * 190 * t) * np.exp(-t / 0.05) * 0.5)
    add(mix, tt, clap, 0.15, 0.05)
# D: sparse kick
for tt in [13.125, 14.375, 15.625, 16.25]:
    add(mix, tt, kick(gain=0.32, decay=0.2, f0=100, f1=40), 1.0, 0.0)
# E: soft final thump
add(mix, 17.5, kick(gain=0.30, decay=0.32, f0=95, f1=38), 1.0, 0.0)
add(mix, 20.42, kick(gain=0.25, decay=0.30, f0=92, f1=38), 1.0, 0.0)

# hats: offbeats in C, light ticks in D
for i in range(28):
    tt = 8.75 + i * 0.15625
    if 13.0 <= tt < 13.125: break
    gain = 0.055 if i % 2 == 1 else 0.03
    n = int(0.04 * SR); t = np.arange(n) / SR
    h = rng.standard_normal(n) * np.exp(-t / 0.012)
    h = np.diff(h, prepend=0)  # high-pass-ish
    add(mix, tt, h, gain, 0.35 if i % 2 else -0.25)
for i, tt in enumerate(np.arange(13.125, 17.0, EIGHTH)):
    if tt in (13.125, 15.0): continue
    n = int(0.05 * SR); t = np.arange(n) / SR
    h = np.diff(rng.standard_normal(n) * np.exp(-t / 0.015), prepend=0)
    add(mix, tt, h, 0.028, 0.3 if i % 2 else -0.3)

# ---------------- Arpeggio / pluck ----------------
# A: sparse enter at 1.25
arp = [(1.25, D5, .16), (1.5625, Fs5, .13), (1.875, A5, .14), (2.1875, E5, .12),
       (2.5, Fs5, .14), (2.8125, A5, .12), (3.125, D6, .13), (3.4375, A5, .11),
       (3.75, Fs5, .10), (4.0625, E5, .09)]
for tt, m, g in arp:
    add(mix, tt, pluck(midi(m), 0.8, 0.3), g, 0.25 if int(tt * 100) % 2 else -0.25)
# B: gentle eighths pattern on Bm chord
pat_b = [B4, Ds4, Fs4, A4, B4, Fs4, Ds4, A4]
for i, tt in enumerate(np.arange(4.375, 8.70, EIGHTH)):
    m = pat_b[i % len(pat_b)]
    add(mix, tt, pluck(midi(m), 0.5, 0.18), 0.09, 0.3 if i % 2 else -0.3)
# B: sparkle rising for zoom at 4.98
for i, m in enumerate([D5, E5, Fs5, A5, B5, D6]):
    add(mix, 4.98 + i * 0.117, pluck(midi(m), 0.8, 0.3, bright=1.2), 0.07, -0.4 + i * 0.16)
# B: descending sparkle for zoom out 7.65
for i, m in enumerate([D6, B5, A5, Fs5, E5]):
    add(mix, 7.65 + i * 0.125, pluck(midi(m), 0.7, 0.25), 0.045, 0.3 - i * 0.14)
# C: brighter driving arp pattern on G
pat_c = [G4, B4, D5, Fs5, A5, Fs5, D5, B4]
for i, tt in enumerate(np.arange(8.75, 13.0, EIGHTH)):
    m = pat_c[i % len(pat_c)]
    g = 0.085 if i % 4 else 0.10
    add(mix, tt, pluck(midi(m), 0.42, 0.15, bright=1.15), g, 0.3 if i % 2 else -0.3)
# D: sparse high bell tones (half notes-ish)
for tt, m, g in [(13.75, E5, .08), (14.0625, B4, .06), (14.6875, C5, .07), (15.625, E5, .08), (16.25, A5, .06), (16.875, B5, .05)]:
    add(mix, tt, bell(midi(m), 2.0, 1.0, gain=g), 1.0, rng.uniform(-0.4, 0.4))
# E: final flourish
for tt, m, g in [(17.9, D5, .085), (18.15, Fs5, .075), (18.4, A5, .065), (18.65, D6, .055), (19.1, A5, .04)]:
    add(mix, tt, pluck(midi(m), 1.2, 0.55, bright=1.1), g, rng.uniform(-0.45, 0.45))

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
# star pings after each pick (quick, quiet)
for tt, n_stars, base in [(9.375, 5, D6), (10.0, 4, E6 if False else D6), (10.3125, 5, A5)]:
    for k in range(n_stars):
        add(mix, tt + 0.06 + k * 0.042, pluck(midi(base + [0, 2, 4, 7, 9, 12][k]), 0.35, 0.12, bright=1.4), 0.055, 0.3 - k * 0.12)
# rejected cards leave / reflow soft swish
sw = noise_sweep(0.55, 900, 2600, gain=0.10, bands=5, curve=1.2)
add(mix, 10.75, sw, 1.0, -0.1)
# toast little positive tick
add(mix, 10.82, pluck(midi(Fs5), 0.4, 0.16, bright=1.2), 0.08, 0.2)

# ---------------- Whooshes / transitions ----------------
# opening burst
add(mix, 0.02, noise_sweep(0.9, 500, 4200, gain=0.16, bands=7, curve=0.7), 1.0, -0.15)
add(mix, 0.02, noise_sweep(0.9, 500, 4200, gain=0.12, bands=7, curve=0.7), 1.0, 0.25)
# landing accents
for i, tt in enumerate([0.68, 0.74, 0.80, 0.86, 0.92]):
    add(mix, tt, tick(0.05, 1.0 + i * 0.1), 1.0, -0.4 + i * 0.2)
add(mix, 0.95, kick(gain=0.22, decay=0.22, f0=90, f1=42), 1.0, 0.0)
# click to select, then the photo lifts out of the grid into the viewer
add(mix, 2.18, tick(0.14, 1.05), 1.0, 0.05)
add(mix, 2.18, pluck(midi(Ds4), 0.25, 0.08, bright=1.1), 0.05, 0.0)
add(mix, 2.55, noise_sweep(1.75, 520, 4800, gain=0.13, bands=6, curve=1.5), 1.0, 0.1)
add(mix, 4.375, tick(0.10, 1.1), 1.0, 0.0)
add(mix, 4.375, bell(midi(A5), 1.4, 0.6, gain=0.045), 1.0, -0.1)
# pan across the zoomed photo in the viewer
add(mix, 5.82, noise_sweep(0.72, 2800, 900, gain=0.045, bands=4, curve=0.9), 1.0, -0.2)
# zoom-out air 7.6
add(mix, 7.55, noise_sweep(0.55, 3200, 900, gain=0.06, bands=4), 1.0, 0.0)
# to culling 8.75
add(mix, 8.62, noise_sweep(0.4, 1200, 4200, gain=0.10, bands=4), 1.0, -0.2)
# to video 13.125
add(mix, 12.95, noise_sweep(0.6, 600, 3600, gain=0.12, bands=5, curve=1.2), 1.0, 0.15)
# controls retract + video expands at 15.0
add(mix, 14.92, noise_sweep(0.85, 3200, 500, gain=0.14, bands=6, curve=0.8), 1.0, -0.3)
add(mix, 15.04, noise_sweep(0.7, 500, 2800, gain=0.10, bands=5, curve=1.0), 1.0, 0.3)
add(mix, 15.0, kick(gain=0.22, decay=0.3, f0=75, f1=36), 1.0, 0.0)
# to logo close 17.5
add(mix, 17.22, noise_sweep(0.8, 400, 3000, gain=0.10, bands=5), 1.0, 0.0)
# logo bell chimes
add(mix, 17.62, bell(midi(D5), 3.2, 1.7, gain=0.095), 1.0, -0.15)
add(mix, 17.84, bell(midi(A5), 3.0, 1.5, gain=0.07), 1.0, 0.2)
add(mix, 18.12, bell(midi(D6), 2.8, 1.3, gain=0.05), 1.0, -0.05)
# orbit ending: sweep tick, airy rotation texture, slowing sparkle, ring lock chime
add(mix, 17.56, tick(0.10, 1.15), 1.0, -0.25)
add(mix, 17.58, noise_sweep(0.68, 3600, 900, gain=0.065, bands=5, curve=0.85), 1.0, 0.25)
add(mix, 17.80, noise_sweep(2.65, 650, 2300, gain=0.050, bands=6, curve=0.95), 1.0, -0.32)
add(mix, 17.80, noise_sweep(2.65, 2300, 650, gain=0.040, bands=6, curve=0.95), 1.0, 0.32)
for tt, m, g, pan in [(18.02, D6, .036, -.42), (18.26, A5, .040, .40), (18.56, Fs5, .038, -.36),
                      (18.92, D6, .036, .38), (19.36, A5, .034, -.30), (19.86, D6, .032, .30),
                      (20.42, A5, .050, -.18), (20.42, Fs5, .036, .22)]:
    add(mix, tt, bell(midi(m), 1.8, 0.9, gain=g), 1.0, pan)
add(mix, 20.42, tick(0.12, 1.25), 1.0, 0.0)
add(mix, 20.42, bell(midi(D5), 2.8, 1.5, gain=0.075), 1.0, 0.0)
add(mix, 20.42, bell(midi(A5), 2.4, 1.2, gain=0.045), 1.0, -0.15)
add(mix, 19.94, noise_sweep(0.50, 520, 3600, gain=0.060, bands=5, curve=1.5), 1.0, 0.0)
add(mix, 20.42, noise_sweep(0.55, 1600, 5400, gain=0.075, bands=5, curve=0.8), 1.0, 0.15)

# ---------------- Master ----------------
# gentle high-shelf tilt via global lows? leave tonal; soft clip safety
peak = np.max(np.abs(mix))
print("pre-master peak", peak, "rms", np.sqrt(np.mean(mix ** 2)))
# fade in 8ms and out 350ms
fade_in = int(0.008 * SR); mix[:, :fade_in] *= np.linspace(0, 1, fade_in) ** 2
fade = int(0.65 * SR); mix[:, -fade:] *= np.cos(np.linspace(0, np.pi / 2, fade)) ** 2
# soft limiter
drive = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
mix = np.tanh(mix * drive * 1.25) / 1.25 if drive != 1.0 else mix
out = Path(sys.argv[1] if len(sys.argv) > 1 else "film/work/audio/score_raw.wav")
out.parent.mkdir(parents=True, exist_ok=True)
data = (np.clip(mix, -1, 1).T * 32767).astype(np.int16)
with wave.open(str(out), "wb") as w:
    w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR); w.writeframes(data.tobytes())
print("wrote", out, "peak", np.max(np.abs(mix)))
