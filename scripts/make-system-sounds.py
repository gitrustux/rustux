"""The system sounds besides startup (2026-12-03, docs/SOUND.md "System
sounds"): short chimes made here, as 16-bit stereo WAV at 48000 Hz, into
files/usr/share/sounds/rustica/. Run again after changing them; the
startup sound is the owner's own (startup.mp3)."""
import math, os, struct, wave

RATE = 48000
OUT = os.path.join(os.path.dirname(__file__), '..', 'files', 'usr', 'share', 'sounds', 'rustica')


def note(freq, start, dur, vol=0.35):
    """A bell-like note: a sine and its octave, a quick attack, a long decay"""
    return (freq, start, dur, vol)


def render(notes, length):
    n = int(RATE * length)
    buf = [0.0] * n
    for freq, start, dur, vol in notes:
        s0 = int(start * RATE)
        for i in range(int(dur * RATE)):
            j = s0 + i
            if j >= n:
                break
            t = i / RATE
            env = min(1.0, t / 0.006) * math.exp(-t * 5.0 / dur)
            buf[j] += vol * env * (math.sin(2 * math.pi * freq * t) + 0.25 * math.sin(4 * math.pi * freq * t))
    peak = max(1e-9, max(abs(x) for x in buf))
    g = min(1.0, 0.8 / peak)
    return [int(max(-1, min(1, x * g)) * 32767) for x in buf]


def save(name, samples):
    with wave.open(os.path.join(OUT, name + '.wav'), 'wb') as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b''.join(struct.pack('<hh', s, s) for s in samples))


C5, E5, G5, A5, C6, E6 = 523.25, 659.25, 783.99, 880.0, 1046.5, 1318.5
save('login', render([note(E5, 0, 0.5), note(A5, 0.12, 0.6), note(E6, 0.24, 0.8, 0.25)], 1.1))
save('logout', render([note(E6, 0, 0.5, 0.25), note(A5, 0.12, 0.6), note(E5, 0.24, 0.8)], 1.1))
save('shutdown', render([note(G5, 0, 0.6), note(E5, 0.18, 0.7), note(C5, 0.36, 1.0)], 1.5))
save('notification', render([note(C6, 0, 0.35, 0.3), note(G5, 0.09, 0.45, 0.3)], 0.6))
save('volume', render([note(A5, 0, 0.08, 0.3)], 0.1))
print('written to', os.path.normpath(OUT))
