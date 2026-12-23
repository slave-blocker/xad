"""Exhaustive ideal shares for two three-slot lanes, no cryptographic primitives.

The public post order is interleaved. At each position the lane is known.
Keep coalition positions, openings and incident pads fixed across worlds.
"""
from collections import Counter
from itertools import combinations, permutations, product


LANES = ((0, 1, 2), (3, 4, 5))
ORDER = (4, 2, 0, 3, 5, 1)
# Tiny additive product group. The integer amount coordinate represents
# slack above a known floor. The two other coordinates are toy blindings.
GROUP = tuple(product(range(4), range(2), range(2)))
ZERO = (0, 0, 0)


def add(a, b, sign=1):
    return ((a[0] + sign * b[0]) % 4,
            (a[1] + sign * b[1]) % 2,
            (a[2] + sign * b[2]) % 2)


def total(rows):
    result = ZERO
    for row in rows:
        result = add(result, row)
    return result


def offsets(coalition, sample):
    """Count every honest edge assignment, merging equal partial states."""
    known = [ZERO] * len(ORDER)
    unknown = []
    for index, (i, j) in enumerate(combinations(range(len(ORDER)), 2)):
        if i in coalition or j in coalition:
            pad = GROUP[(5 * index + sample) % len(GROUP)]
            known[i] = add(known[i], pad)
            known[j] = add(known[j], pad, -1)
        else:
            unknown.append((i, j))

    states = Counter({tuple(known): 1})
    for i, j in unknown:
        expanded = Counter()
        for state, count in states.items():
            row = list(state)
            for pad in GROUP:
                row[i] = add(state[i], pad)
                row[j] = add(state[j], pad, -1)
                expanded[tuple(row)] += count
        states = expanded
    assert states.total() == len(GROUP) ** len(unknown)
    assert all(total(state) == ZERO for state in states)
    return states


def assignments(coalition):
    """Yield source indices in public post order, fixing coalition slots."""
    free = [tuple(i for i in lane if i not in coalition) for lane in LANES]
    for choices in product(*(permutations(lane) for lane in free)):
        mapping = list(range(len(ORDER)))
        for slots, sources in zip(free, choices):
            for slot, source in zip(slots, sources):
                mapping[slot] = source
        yield tuple(mapping[i] for i in ORDER)


def observations(states, openings, order):
    seen = Counter()
    for pads, count in states.items():
        transcript = tuple(add(openings[i], pads[i]) for i in order)
        seen[transcript] += count
    return seen


def check(coalition, sample, expected_orders):
    states = offsets(coalition, sample)
    orders = list(assignments(coalition))
    assert len(set(orders)) == len(orders) == expected_orders
    # Sources 2 and 5 are always honest, in different lanes. Vary their
    # amounts and blindings while preserving the joint opening triple.
    assert coalition.isdisjoint({2, 5})
    base = [(0, i % 2, (i // 2) % 2) for i in range(len(ORDER))]
    base[2] = (1, 1, 0)
    base[5] = (1, 0, 1)
    changed = base.copy()
    changed[2] = (2, 0, 1)
    changed[5] = (0, 1, 0)
    assert total(base) == total(changed)
    assert total(base[:3]) != total(changed[:3])

    baseline = observations(states, base, ORDER)
    honest = len(ORDER) - len(coalition)
    assert len(baseline) == len(GROUP) ** (honest - 1)
    assert len(set(baseline.values())) == 1
    assert all(total(row) == total(base) for row in baseline)
    for order in orders:
        for openings in (base, changed):
            assert observations(states, openings, order) == baseline

    # Merely preserving the numeric total is insufficient for this layer.
    different = base.copy()
    different[2] = (1, 0, 0)
    assert total(different)[0] == total(base)[0]
    assert baseline.keys().isdisjoint(observations(states, different, ORDER))
    print(sample, honest, len(orders), states.total(), len(baseline), sep=",")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    print("known_pad_sample,honest,assignments,edge_assignments,transcripts")
    for sample in (1, 6):
        check({0, 3}, sample, 4)
        check({0, 3, 4}, sample, 2)
        check({0, 1, 3, 4}, sample, 1)
