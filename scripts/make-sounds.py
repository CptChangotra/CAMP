#!/usr/bin/env python3
"""Synthesize CAMP's alert sounds from plain sine waves.

Nothing is sampled, so there is no third-party copyright. The sounds in
assets/sounds are dedicated to the public domain (CC0 1.0).
"""

import math
import struct
import wave
from pathlib import Path

RATE = 44100
OUT = Path(__file__).resolve().parent.parent / "assets" / "sounds"

BELL = [(1, 1.0), (2.0, 0.45), (3.01, 0.2), (4.2, 0.1)]
SOFT = [(1, 1.0), (2, 0.18), (3, 0.05)]
WOOD = [(1, 1.0), (2.76, 0.35), (5.4, 0.12)]

# name: [(start, frequency, decay in seconds, loudness, partials)]
SOUNDS = {
    # For a limit: falling or low.
    "dusk": [(0.0, 587.33, 0.5, 0.8, SOFT), (0.17, 440.0, 0.5, 0.8, SOFT), (0.34, 349.23, 0.9, 0.9, SOFT)],
    "knock": [(0.0, 220.0, 0.09, 1.0, WOOD), (0.16, 220.0, 0.09, 1.0, WOOD), (0.32, 174.61, 0.16, 1.0, WOOD)],
    "gong": [(0.0, 130.81, 1.5, 1.0, BELL), (0.0, 131.9, 1.5, 0.5, BELL)],
    # For an agent that waits: short and hard to miss.
    "nudge": [(0.0, 880.0, 0.12, 0.9, SOFT), (0.11, 1174.66, 0.12, 0.9, SOFT), (0.36, 880.0, 0.12, 0.9, SOFT), (0.47, 1174.66, 0.35, 1.0, SOFT)],
    "doorbell": [(0.0, 659.26, 0.9, 1.0, BELL), (0.38, 523.25, 1.3, 1.0, BELL)],
    "alert": [(i * 0.16, f, 0.13, 1.0, [(1, 1.0), (3, 0.3), (5, 0.15)]) for i, f in enumerate([740.0, 740.0, 987.77])],
    # For a reset: rising or bright.
    "sunrise": [(0.0, 392.0, 0.5, 0.7, SOFT), (0.13, 493.88, 0.5, 0.7, SOFT), (0.26, 587.33, 0.5, 0.75, SOFT), (0.39, 783.99, 1.0, 0.9, SOFT)],
    "chime": [(0.0, 1046.5, 0.8, 0.7, BELL), (0.18, 1567.98, 1.1, 0.6, BELL)],
    "sparkle": [(i * 0.07, f, 0.35, 0.55, SOFT) for i, f in enumerate([1046.5, 1318.51, 1567.98, 2093.0, 2637.02])],
}


def render(notes):
    length = max(start + decay * 1.6 for start, _, decay, _, _ in notes) + 0.05
    out = [0.0] * int(length * RATE)
    for start, freq, decay, loud, partials in notes:
        first = int(start * RATE)
        for i in range(first, len(out)):
            t = (i - first) / RATE
            attack = min(1.0, t / 0.006)
            for ratio, level in partials:
                fall = math.exp(-t * 4.6 * ratio**0.5 / decay)
                out[i] += attack * fall * loud * level * math.sin(2 * math.pi * freq * ratio * t)
    fade = int(0.03 * RATE)
    for i in range(fade):
        out[-1 - i] *= i / fade
    peak = max(map(abs, out))
    return [s / peak * 0.55 for s in out]


OUT.mkdir(parents=True, exist_ok=True)
for name, notes in SOUNDS.items():
    samples = render(notes)
    with wave.open(str(OUT / f"{name}.wav"), "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(RATE)
        f.writeframes(b"".join(struct.pack("<h", int(s * 32767)) for s in samples))
    print(f"{name}.wav  {len(samples) / RATE:.2f}s")
