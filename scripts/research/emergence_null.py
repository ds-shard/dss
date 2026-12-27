#!/usr/bin/env python3
"""The synthetic groups behind the tables of RFC-0050.

Usage: OPENBLAS_NUM_THREADS=1 python3 scripts/research/emergence_null.py   (needs numpy, ~5 min on 4 cores)

Psi (Rosas et al. 2020) of the mean of a group, at a lag of one step. Every series becomes ranks
(no ties: the synthetic values are continuous), then normal scores; the mutual information of two
series with correlation r is -ln(1 - r^2) / 2, in nats. Seeds are fixed, so a run repeats.
"""
from collections import Counter
from multiprocessing import Pool
from statistics import NormalDist

import numpy as np

MEMBERS, BYSTANDERS, RUNS, WARMUP = 8, 80, 60, 200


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


def verdict(x, draw, rng):
    """Both comparisons in a row, for a group whose series are the columns of x."""
    steps, value = x.shape[0], psi(x)
    turned = np.array([
        psi(np.column_stack([np.roll(column, rng.integers(20, steps - 20)) for column in x.T]))
        for _ in range(199)
    ])
    if (1 + (turned >= value).sum()) / 200 <= 0.005:
        return "complementar"
    if (1 + (turned <= value).sum()) / 200 > 0.005:
        return "soma"
    drawn = np.array([psi(draw()) for _ in range(99)])
    return "unissono" if (1 + (drawn <= value).sum()) / 100 <= 0.01 else "mesma causa"


def shared_members(job):
    """RFC-0050 §3: `shared` of 8 members also belong to a guild of 8 that copies itself.

    The verdict on the 8, then on those left without the shared ones. `united` groups copy
    themselves too; whoever is in both copies each by half.
    """
    shared, united, steps, run = job
    rng = np.random.default_rng([run, steps, shared, 50 * united, 7])
    people = 2 * MEMBERS + BYSTANDERS
    measured = np.arange(MEMBERS)
    guild = np.r_[np.arange(shared), np.arange(MEMBERS, 2 * MEMBERS - shared)]
    ties = [guild] + ([measured] if united else [])
    count = np.zeros(people)
    for tie in ties:
        count[tie] += 1
    x = np.zeros((steps + WARMUP, people))
    for t in range(1, steps + WARMUP):
        pull = np.zeros(people)
        for tie in ties:
            pull[tie] += x[t - 1, tie].mean()
        pull = np.where(count > 0, 0.5 * x[t - 1] + 0.5 * pull / np.maximum(count, 1), x[t - 1])
        x[t] = 0.9 * pull + rng.normal(size=people)
    x, others = x[WARMUP:], np.arange(MEMBERS, people)
    rest, strangers = measured[shared:], np.setdiff1d(others, guild)

    def drawn(pool, size):
        return lambda: x[:, rng.choice(pool, size, replace=False)]

    return (verdict(x[:, measured], drawn(others, MEMBERS), rng),
            verdict(x[:, rest], drawn(strangers, len(rest)), rng))


def institution(job):
    """RFC-0050 §3: 7 strangers and an institution of 4 people, `twice` of them among the 7.

    The verdict when the institution is the mean of its people, then of those not yet counted.
    """
    twice, steps, run = job
    rng = np.random.default_rng([run, steps, twice, 3])
    people = 11 + 11 * 10
    x = np.zeros((steps + WARMUP, people))
    for t in range(1, steps + WARMUP):
        x[t] = 0.9 * x[t - 1] + rng.normal(size=people)
    x = x[WARMUP:]
    staff = np.r_[np.arange(twice), np.arange(7, 11 - twice)]

    def judged(inside):
        def with_institution(direct, within):
            return np.column_stack([x[:, direct]] + ([x[:, within].mean(1)] if len(within) else []))

        def draw():
            who = rng.choice(np.arange(11, people), 7 + len(inside), replace=False)
            return with_institution(who[:7], who[7:])

        return verdict(with_institution(np.arange(7), inside), draw, rng)

    return judged(staff), judged(staff[staff >= 7])


def mixed_town(job):
    """RFC-0050 §3: 8 townsfolk, strangers, in a crisis that moves townsfolk more than players.

    The verdict against anyone around, then against townsfolk only.
    """
    steps, run = job
    rng = np.random.default_rng([run, steps, 9])
    weight, crisis = np.r_[np.full(MEMBERS + BYSTANDERS, 0.8), np.full(BYSTANDERS, 0.2)], 0.0
    x = np.zeros((steps + WARMUP, len(weight)))
    for t in range(1, steps + WARMUP):
        crisis = 0.9 * crisis + rng.normal()
        x[t] = 0.9 * x[t - 1] + weight * crisis + rng.normal(size=len(weight))
    x = x[WARMUP:]
    return tuple(
        verdict(x[:, :MEMBERS], lambda: x[:, MEMBERS + rng.choice(pool, MEMBERS, replace=False)], rng)
        for pool in (2 * BYSTANDERS, BYSTANDERS)
    )


def crowd(job):
    """RFC-0050 §2: do 8 strangers in a crisis pass for a group, with this many bystanders?"""
    bystanders, steps, run = job
    rng = np.random.default_rng([run, steps, bystanders, 11])
    people, crisis = MEMBERS + bystanders, 0.0
    x = np.zeros((steps + WARMUP, people))
    for t in range(1, steps + WARMUP):
        crisis = 0.9 * crisis + rng.normal()
        x[t] = 0.9 * x[t - 1] + 0.8 * crisis + rng.normal(size=people)
    x = x[WARMUP:]
    draw = lambda: x[:, MEMBERS + rng.choice(bystanders, MEMBERS, replace=False)]
    return verdict(x[:, :MEMBERS], draw, rng) == "unissono"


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
        print("How many bystanders it takes (§2): strangers in a crisis still in unison")
        for steps in (400, 1600):
            for bystanders in (24, 40, 80):
                kept = sum(pool.map(crowd, [(bystanders, steps, run) for run in range(5 * RUNS)]))
                print(f"{steps:5} {bystanders:3} bystanders {kept:3}/{5 * RUNS}")
        print("Towns (§3): verdicts without the rule, then with it")
        towns = [(f"{shared} of 8 shared, {'united' if united else 'strangers'}", shared_members, (shared, united))
                 for united in (False, True) for shared in (2, 4, 5)]
        towns += [(f"institution, {twice} of 4 twice", institution, (twice,)) for twice in (0, 2, 4)]
        towns += [("mixed town", mixed_town, ())]
        for steps in (400, 1600):
            for name, measure, args in towns:
                out = pool.map(measure, [(*args, steps, run) for run in range(RUNS)])
                before, after = (dict(sorted(Counter(side).items())) for side in zip(*out))
                print(f"{steps:5} {name:28} {before}  ->  {after}")


if __name__ == "__main__":
    main()
