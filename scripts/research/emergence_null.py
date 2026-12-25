#!/usr/bin/env python3
"""The synthetic groups behind the tables of RFC-0050.

Usage: OPENBLAS_NUM_THREADS=1 python3 scripts/research/emergence_null.py   (needs numpy, ~90 s)

Psi (Rosas et al. 2020) of the mean of a group, at a lag of one step. Every series becomes ranks
(no ties: the synthetic values are continuous), then normal scores; the mutual information of two
series with correlation r is -ln(1 - r^2) / 2, in nats. Seeds are fixed, so a run repeats.
"""
from multiprocessing import Pool
from statistics import NormalDist

import numpy as np

MEMBERS, BYSTANDERS, RUNS, WARMUP = 8, 40, 60, 200


def normal_scores(x):
    steps = x.shape[0]
    scores = np.array([NormalDist().inv_cdf((i + 0.5) / steps) for i in range(steps)])
    return scores[np.argsort(np.argsort(x, axis=0), axis=0)]


def psi(x):
    z = normal_scores(np.column_stack([x, x.mean(1)]))
    now, later = z[:-1] - z[:-1].mean(0), z[1:, -1] - z[1:, -1].mean()
    r = (now * later[:, None]).sum(0) / np.sqrt((now**2).sum(0) * (later**2).sum())
    info = -0.5 * np.log(1 - np.minimum(r * r, 1 - 1e-12))
    return info[-1] - info[:-1].sum()


def group(kind, steps, rng):
    x, crisis = np.zeros((steps + WARMUP, MEMBERS)), 0.0
    for t in range(1, steps + WARMUP):
        noise, mean = rng.normal(size=MEMBERS), x[t - 1].mean()
        if kind == "sozinhos":
            x[t] = 0.9 * x[t - 1] + noise
        elif kind == "imitam":
            x[t] = 0.9 * (0.5 * x[t - 1] + 0.5 * mean) + noise
        elif kind == "mesma crise":
            crisis = 0.9 * crisis + rng.normal()
            x[t] = 0.9 * x[t - 1] + 0.5 * crisis + noise
        elif kind == "compensam":
            kept = 0.9 * mean + 0.3 * rng.normal()
            x[t] = 2 * noise - (2 * noise).mean() + kept
    return x[WARMUP:]


def against_shuffles(job):
    """RFC-0050 §1: Psi, and where it falls among 199 copies with each member turned in time."""
    kind, steps, run = job
    rng = np.random.default_rng([run, steps, len(kind)])
    x = group(kind, steps, rng)
    value = psi(x)
    turned = np.array([
        psi(np.column_stack([np.roll(x[:, j], rng.integers(20, steps - 20)) for j in range(MEMBERS)]))
        for _ in range(199)
    ])
    above, below = (1 + (turned >= value).sum()) / 200, (1 + (turned <= value).sum()) / 200
    return value, "complementar" if above <= 0.005 else "unissono" if below <= 0.005 else "soma"


def against_bystanders(job):
    """RFC-0050 §2: is a group's Psi below that of 99 groups drawn from who lived the same event?"""
    copying, crisis_weight, steps, run = job
    rng = np.random.default_rng([run, steps, int(copying * 100), int(crisis_weight * 100)])
    x, crisis = np.zeros((steps + WARMUP, MEMBERS + BYSTANDERS)), 0.0
    for t in range(1, steps + WARMUP):
        crisis, pull = 0.9 * crisis + rng.normal(), x[t - 1].copy()
        pull[:MEMBERS] = (1 - copying) * pull[:MEMBERS] + copying * pull[:MEMBERS].mean()
        x[t] = 0.9 * pull + crisis_weight * crisis + rng.normal(size=MEMBERS + BYSTANDERS)
    x = x[WARMUP:]
    value = psi(x[:, :MEMBERS])
    drawn = np.array([
        psi(x[:, MEMBERS + rng.choice(BYSTANDERS, MEMBERS, replace=False)]) for _ in range(99)
    ])
    return (1 + (drawn <= value).sum()) / 100 <= 0.01


def main():
    with Pool() as pool:
        print("Against shuffled copies (§1)")
        for steps in (100, 400, 1600):
            for kind in ("sozinhos", "imitam", "mesma crise", "compensam"):
                out = pool.map(against_shuffles, [(kind, steps, run) for run in range(RUNS)])
                values, verdicts = np.array([v for v, _ in out]), [w for _, w in out]
                counts = {w: verdicts.count(w) for w in ("complementar", "unissono", "soma")}
                print(f"{steps:5} {kind:12} median {np.median(values):6.2f}  "
                      f"above 0: {(values > 0).sum():2}/{RUNS}  {counts}")
        print("Against bystanders (§2), 400 steps: still in unison")
        for copying, weight, name in ((0.5, 0.5, "guilda na crise"), (0.5, 0, "guilda sem crise"),
                                      (0, 0.5, "desconhecidos na crise"), (0, 0, "desconhecidos sem crise")):
            kept = sum(pool.map(against_bystanders, [(copying, weight, 400, r) for r in range(RUNS)]))
            print(f"      {name:24} {kept:2}/{RUNS}")


if __name__ == "__main__":
    main()
