"""Finite checks for the public ring layout. No keys, ledger or signatures."""
from collections import Counter
from itertools import combinations, product
from math import comb


def pair_counts():
    for shared in range(17):
        first = set(range(16))
        second = set(range(16 - shared, 32 - shared))
        assignments = [(i, j) for i in first for j in second if i != j]
        assert len(assignments) == 256 - shared
        sets = {frozenset(pair) for pair in assignments}
        assert len(sets) == 256 - shared - comb(shared, 2)
        assert not frozenset.intersection(*sets)
        if shared == 1:
            common, = first & second
            assert sum(common not in row for row in sets) == 225
        if shared in (0,1,16):
            print("PAIR", shared, len(assignments), len(sets), sep=",")


def field_product(a, b):
    # Independent polynomial product followed by long division.
    terms = [a << i for i in range(4) if b & (1 << i)]
    v = 0
    for term in terms:
        v ^= term
    while v >= 16:
        v ^= 0b10011 << (v.bit_length() - 5)
    return v


def incidence():
    rings = [frozenset((m, field_product(a, m) ^ b) for m in range(16))
             for a, b in product(range(16), repeat=2)]
    assert len(set(rings)) == 256
    occurrences = Counter(slot for ring in rings for slot in ring)
    assert len(occurrences) == 256 and set(occurrences.values()) == {16}
    overlaps = Counter(len(r & s) for r, s in combinations(rings, 2))
    assert overlaps == {0:1920, 1:30720}
    print("LAYOUT", len(rings), len(occurrences), overlaps[0], overlaps[1], sep=",")
    for cap in (8,14):
        # For 6 or more distinct types use any 6 of them.
        surplus = []
        for types in range(1,65):
            r = min(6,types)
            neighbors = 16*r - comb(r,2)
            surplus.append(neighbors - min(64, types*cap))
        assert min(surplus) == 16-cap
        print("GUARANTEED_SPARE", cap, min(surplus), sep=",")
    # Three lines meet at three different points. Each has 14
    # exclusive candidates. Give each line one other point, cyclically.
    x,y,z = rings[0], rings[16], rings[33]
    assert len(x | y | z) == 45 and not x & y & z
    partition = (x - y, y - z, z - x)
    assert all(len(s) == 15 for s in partition)
    assert len(set().union(*partition)) == 45
    print("TIGHT_SUBSET", 3, 15, 45, sep=",")


def tiny_check():
    # Exhaust all ordered rows on four slots, with three choices
    # per post. Verify the surplus condition for deleting any one slot.
    rings = list(combinations(range(4), 3))
    cases = 0
    for n in range(1,5):
        for rows in product(rings, repeat=n):
            possible = [a for a in product(*rows) if len(set(a)) == n]
            slack = min(len(set().union(*sub)) - k
                        for k in range(1,n+1) for sub in combinations(rows,k))
            assert bool(possible) == (slack >= 0)
            assert all(any(v not in a for a in possible) for v in range(4)) == (slack >= 1)
            if slack >= 1:
                for i, ring in enumerate(rows):
                    assert {a[i] for a in possible} == set(ring)
            cases += 1
    print("SMALL", cases, sep=",")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    pair_counts()
    incidence()
    tiny_check()
