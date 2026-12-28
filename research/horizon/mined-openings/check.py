#!/usr/bin/env python3
"""Reproduce the combinatorics and the issuance limits with integer counts."""
from collections import Counter
from itertools import combinations
from math import comb

POINTS = range(128)
DIRECTIONS = range(1, 128)
PERIOD = 345_600


def rosters():
    counts = Counter()
    pairs = Counter()
    found = set()
    for a in DIRECTIONS:
        left = frozenset(i for i in POINTS if (a & i).bit_count() % 2 == 0)
        right = frozenset(POINTS) - left
        assert len(left) == len(right) == 64
        for side in (left, right):
            counts.update(side)
            pairs.update(combinations(sorted(side), 2))
            found.add(side)
    assert len(found) == 254
    assert counts == Counter({i: 127 for i in POINTS})
    assert len(pairs) == 8128 and set(pairs.values()) == {63}
    through_x = [r for r in found if 0 in r]
    assert all(len(a & b) == 32 for a, b in combinations(through_x, 2))
    assert all(len(a & b) == 0 or len(a & b) == 32 for a, b in combinations(found, 2))
    basis = {0, 1, 2, 4, 8, 16, 32, 64}
    assert all(r & basis for r in found)
    assert all(any(r.isdisjoint(basis - {x}) for r in found) for x in basis)
    assert all(r & {1, 2, 3} for r in through_x)
    assert any(r.isdisjoint({1, 2, 3}) for r in found)
    print("128 seats, 254 distinct rosters, 127 per seat, 63 per pair.")
    print("Through a fixed seat, any two distinct rosters share 31 companions.")
    print("The 8-point affine basis meets both sides of all 127 splits.")


def count_absences():
    # Translate the signer to 0. A direction a works exactly when a.y=1
    # for every absent y. Count successful unordered sets by dimension t
    # of their affine span. The span must exclude 0.
    by_dimension = [127, 0, 0, 0, 0, 0, 0]
    yield 1
    for d in range(1, 128):
        # A t-flat avoiding 0 belongs to 2**(6-t) allowed half spaces.
        incidences = sum(n << (6 - t) for t, n in enumerate(by_dimension))
        assert incidences == 127 * comb(64, d)
        yield sum(by_dimension)
        new = [0] * 7
        for t, n in enumerate(by_dimension):
            # Add an unused point in the flat, or one outside its linear
            # span. The other points would put 0 in the new affine span.
            new[t] += n * (2**t - d)
            if t < 6:
                new[t + 1] += n * (128 - 2 ** (t + 1))
        assert all(q >= 0 and q % (d + 1) == 0 for q in new)
        by_dimension = [q // (d + 1) for q in new]


def odds():
    exact = list(count_absences())
    masks = [sum(1 << (a - 1) for a in DIRECTIONS if (y & a).bit_count() % 2)
             for y in POINTS]
    assert masks[1] & masks[2] & masks[3] == 0
    for d in range(4):
        hist = Counter()
        for missing in combinations(DIRECTIONS, d):
            choices = (1 << 127) - 1
            for other in missing:
                choices &= masks[other]
            hist[choices.bit_count()] += 1
        assert sum(hist.values()) - hist[0] == exact[d]
        print(f"{d} absent, options -> cases {dict(sorted(hist.items()))}")
    assert exact[3] == 330_708 and comb(127, 3) - exact[3] == 2667
    assert exact[64] == 127 and not any(exact[65:])
    print("absent  successful         all                 any %     fixed %")
    for d in range(13):
        all_sets = comb(127, d)
        print(f"{d:>6}  {exact[d]:>15}    {all_sets:>15}"
              f"  {100 * exact[d]/all_sets:>10.6f}  {100 * comb(64, d)/all_sets:>10.6f}")


def budget():
    eligible = sum(h % PERIOD >= 3 for h in range(PERIOD + 1, 2 * PERIOD + 1))
    assert eligible == PERIOD - 3
    print(f"Eligible heights per later period at most {eligible:,} per strand.")
    print(f"Filling them requires at least {eligible * 128:,} fresh seats per strand.")
    print(f"At target cadence, eight strands make {8 * 86400 // 120:,} masters per day.")
    print(f"Conservative extra reserve per strand {PERIOD:,} atoms.")
    print(f"Initial two periods plus maximum eligible premiums {2 * PERIOD * 264_000 + eligible:,} atoms.")
    assert 2 * PERIOD * 264_000 + eligible <= 184_467_440_737
    assert 8 * 86400 // 120 == 5760


if __name__ == "__main__":
    rosters()
    odds()
    budget()
