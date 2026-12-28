"""Design the FIR filter bank in kodecs-aec/src/taps.rt.

Clean room: the prototype comes from the textbook conditions for a pseudo-QMF
cosine-modulated bank (Vaidyanathan, "Multirate Systems and Filter Banks",
section 8), not from another implementation's coefficients.

Run it from the workspace root with Python 3 and numpy. The default checks the
committed table bit for bit, and `--write` replaces it:

    nix-shell -p 'python3.withPackages (p: [ p.numpy ])' \
        --run 'python kodecs-aec-harness/design.py'

The committed bits need an OpenBLAS kernel with FMA, as any CPU since Haswell
picks (checked with OPENBLAS_CORETYPE=Haswell, Zen and SkylakeX). Without FMA
the solver rounds differently, which moves some taps by up to 2.4e-10.
"""

import os
import sys

# Reductions split among threads round differently. Set before importing numpy.
os.environ["OPENBLAS_NUM_THREADS"] = "1"

import numpy as np

TAPS = "kodecs-aec/src/taps.rt"
BANDS = {2: ["LOW32", "HIGH32"], 3: ["LOW48", "MID48", "HIGH48"]}
HALF_LENGTH = 32  # The prototype has 2 * HALF_LENGTH taps per band.
KAISER_BETA = 8
STOP = 0.625  # Stopband edge in units of one 8 kHz band, or 5 kHz.
STEPS = 12  # Gauss-Newton steps at each weight.


def design(m):
    """Return the m forward analysis rows. Synthesis uses their time reversal."""
    n = 2 * HALF_LENGTH * m
    t = np.arange(n) - (n - 1) / 2
    prototype = np.sinc(t / (2 * m)) / (2 * m) * np.kaiser(n, KAISER_BETA)

    # The symmetric prototype's response is linear in its first half.
    u = np.linspace(0, m, n * 4 + 1)
    response = 2 * np.cos(np.pi * np.outer(u / m, t[: n // 2]))
    stopband = response[u >= STOP]

    # Reconstruction needs the prototype's self-correlation, for each pair of
    # polyphase components, to be a unit impulse. That is quadratic in the taps.
    def residual(half, weight):
        a = np.r_[half, half[::-1]]
        errors, jacobian = [], []
        for offset in range((m + 1) // 2):
            for lag in range(HALF_LENGTH):
                left = np.arange(offset, n - 2 * lag * m, m)
                right = left + 2 * lag * m
                errors.append(2 * m * m * (a[left] @ a[right]) - (lag == 0))
                row = np.zeros(n)
                row[left] += 2 * m * m * a[right]
                row[right] += 2 * m * m * a[left]
                jacobian.append(row[: n // 2] + row[::-1][: n // 2])
        return (
            np.r_[weight * np.array(errors), stopband @ half],
            np.vstack([weight * np.array(jacobian), stopband]),
        )

    # Trade stopband energy for ever tighter reconstruction, halving each
    # Gauss-Newton step until it improves.
    half = prototype[: n // 2]
    for weight in (1, 10, 100):
        for _ in range(STEPS):
            y, jacobian = residual(half, weight)
            step = np.linalg.lstsq(jacobian, -y, rcond=1e-10)[0]
            for _ in range(25):
                trial, _ = residual(half + step, weight)
                if trial @ trial < y @ y:
                    break
                step *= 0.5
            else:
                break
            half += step

    prototype = np.r_[half, half[::-1]]
    return [
        2 * prototype * np.cos((k + 0.5) * np.pi / m * t + (-1) ** k * np.pi / 4)
        for k in range(m)
    ]


def render():
    lines = ["//! Time-reversed FIR rows from kodecs-aec-harness/design.py.", ""]
    for m, names in BANDS.items():
        for name, row in zip(names, design(m)):
            row = row[::-1].astype(np.float32)
            row[abs(row) < 1e-15] = 0
            lines.append(f"pub static {name}: [f32; {len(row)}] = [")
            for chunk in row.reshape(-1, 8):
                lines.append("    " + ", ".join(str(x) for x in chunk) + ",")
            lines += ["];", ""]
    return "\n".join(lines)


if __name__ == "__main__":
    table = render()
    if sys.argv[1:] == ["--write"]:
        with open(TAPS, "w", encoding="utf-8", newline="\n") as f:
            f.write(table)
    elif sys.argv[1:]:
        sys.exit(__doc__)
    elif open(TAPS, encoding="utf-8").read() != table:
        sys.exit(f"{TAPS} differs from the design")
