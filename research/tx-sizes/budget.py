"""Bound the size of the full-interval digit schedules in this experiment."""

from itertools import combinations, count
from math import comb, prod

CAPACITY = 184_467_440_737

# These are sufficient upper bounds to decide the cheapest degree. Their
# exact values need not be optimal. All other degrees use (2k choose k).
LIMITS = {4: 66, 5: 229, 7: 3132}


def can_cover(k, wanted):
    """Can k of 2k integer roots yield a gapless alphabet this wide?"""
    # Equal roots merge all pairs differing only by those two indices.
    # This rules out repetitions at every threshold used here.
    assert comb(2 * k, k) - comb(2 * k - 2, k - 1) < wanted

    def extend(roots, left, previous):
        remaining = 2 * k - len(roots)
        upper = 0
        # For every choice of k-j future roots, j existing ones contribute
        # at most this many distinct sums. Overlaps only reduce the total.
        for j in range(max(0, k - remaining), min(k, len(roots)) + 1):
            sums = {sum(group) for group in combinations(roots, j)}
            upper += len(sums) * comb(remaining, k - j)
            if j == left:
                minimum = sum(roots[:left])
                gap = next(d for d in count() if minimum + d not in sums)
        if upper < wanted:
            return False
        if not remaining:
            return gap == upper

        # The cheapest change involving a new root x raises the minimum
        # by 1-x on the left or x on the right. Add roots in nondecreasing
        # order of that cost. At least one must still fill the first gap.
        for cost in range(previous, gap + 1):
            if left < k and 1 - cost < roots[0]:
                if extend([1 - cost] + roots, left + 1, cost):
                    return True
            # Reflection lets the first extension go to the left.
            if len(roots) > 2 and len(roots) - left < k and cost > roots[-1]:
                if extend(roots + [cost], left, cost):
                    return True
        return False

    # The smallest positive increase swaps the two middle roots, so
    # their gap is one. Translation does not change the alphabet.
    return extend([0, 1], 1, 1)


def pairs_needed(degree):
    # best[b] is an upper bound on the number of different messages with
    # b coefficient pairs, allowing any mixture of degrees through degree.
    best = [1]
    while best[-1] < CAPACITY:
        b = len(best)
        best.append(max(
            best[b - k] * LIMITS.get(k, comb(2 * k, k))
            for k in range(1, min(degree, b) + 1)
        ))
    return len(best) - 1


def ternary_floor(outputs):
    """Lower bound for groups of balanced trits plus individual bits."""
    # A group of r trits costs r+1 G1 and r G2 points. The maximum r
    # determines the 2r+2 shared G1 powers. Two G2 multipliers are shared
    # and every output has a G2 link. Count everything in units of 48 B.
    # Larger totals only increase cost after one radix covers the range.
    trits = next(t for t in count(1) if 3**t >= CAPACITY)
    bits = (CAPACITY - 1).bit_length()
    return 48 * min(
        2 * r + 6 + outputs * (3 * t + (t + r - 1) // r + 3 * b + 2)
        for r in range(1, trits + 1)
        for t in range(r, trits + 1)
        for b in range(bits + 1)
        if 3**t * 2**b >= CAPACITY
    )


# Each item is the number of possibilities for the leading byte of
# one BLS field. Derive wire lengths without importing the Rust encoder.
G1 = (55,)
G2 = (55, 27)
SHAPES = ((1, 1), (1, 2), (2, 1), (2, 2))
OTHER = (2496, 2925, 3697, 4126)


def byte_width(count):
    return ((count - 1).bit_length() + 7) // 8


def packed(fields):
    return 47 * len(fields) + sum(
        byte_width(prod(fields[i:i + 19])) for i in range(0, len(fields), 19)
    )


def selector(inputs, mode):
    prepared = mode in ("prepared", "ternary", "v15")
    shared = G1 * 3 + G2 * (4 if prepared else 6)
    if mode == "v15":
        shared = G1 * 2 + G2 * 2
    local = G1 * 4 + G2 * 2
    if inputs == 1 and not prepared:
        shared, local = G1 * 7 + G2 * 8, ()
    slots = (G2 + G1) * 15 + G1
    rows = 2 * (inputs + 1)
    return shared + (local + slots) * inputs + G2 * rows + G1 * rows


def interval(outputs, mode):
    if mode in ("ternary", "v15") and outputs == 1:
        # Two multipliers, powers 2, 3, 4, 6, 8, 10, 12, 14 and
        # the factors for seven base-27 digits, a base-9 digit and a bit.
        powers = G2 * 2 + G1 * 8
        factors = (G1 * 4 + G2 * 3) * 7 + G1 * 3 + G2 * 2 + G1 + G2
        return powers + factors + G2
    if mode == "v14":
        degrees = [2] * 15
    elif outputs == 1:
        degrees = [3] * 8 + [2, 1]
    else:
        degrees = [6] * 4
    powers = G2 * 2 + G1 * (4 * max(degrees) - 2)
    factors = sum((G1 * k + G2 * k for k in degrees), ())
    return powers + (factors + G2) * outputs


def check_wire(best):
    for mode, expected in (
        ("v14", (11224, 16039, 15287, 20103)),
        ("digits", (10985, 15087, 15049, 19150)),
        ("prepared", (10794, 14896, 14857, 18959)),
        ("ternary", (10652, 14896, 14715, 18959)),
        ("v15", (10414, 14658, 14477, 18720)),
    ):
        for (inputs, outputs), rest, signed in zip(SHAPES, OTHER, expected):
            ranges = interval(outputs, mode)
            if mode in ("ternary", "v15") and outputs == 1:
                assert 48 * len(ranges) == 4512
            elif mode != "v14":
                assert 48 * len(ranges) == best[outputs - 1]
            fields = selector(inputs, mode) + ranges
            assert rest + packed(fields) == signed
            print(f"{mode} {inputs}->{outputs} proof={packed(fields)} signed={signed}")

    # An optimistic lower bound for packing any sequence of compressed
    # points. At least half the fields carry flags. Even using one big
    # integer for all prefixes cannot fit more than this many raw bytes.
    def minimum(fields):
        prefixes = 55 ** ((fields + 1) // 2) * 27 ** (fields // 2)
        return OTHER[-1] + 47 * fields + byte_width(prefixes)

    available = max(
        n for n in range(0, 16 * 1024, 48) if minimum((best[1] + n) // 48) <= 16 * 1024
    )
    per_slot = 2 * (15 * 96 + 16 * 48)
    assert available == 3984 and available < per_slot
    print(f"2->2 optimistic selector budget for 16 KiB: {available} raw bytes")


def main():
    if not __debug__:
        raise RuntimeError("run without -O so the checks execute")
    assert can_cover(4, 66)
    for k, limit in LIMITS.items():
        assert not can_cover(k, limit + 1)
        print(f"Degree {k} has at most {limit} consecutive digits")

    best = [10**9, 10**9]
    for degree in count(1):
        # Two G2 points plus one G1 per power except 1 and 4k-1.
        shared = 192 + 48 * (4 * degree - 2)
        if shared >= max(best):
            break
        pairs = pairs_needed(degree)
        costs = [shared + outputs * (96 + 144 * pairs) for outputs in (1, 2)]
        best = [min(x, y) for x, y in zip(best, costs)]
        if degree <= 8:
            print(f"Degree {degree}, at least {pairs} pairs, range bytes >= {costs}")

    assert best == [4656, 8352]
    ternary = [ternary_floor(outputs) for outputs in (1, 2)]
    assert ternary == [4512, 8352]
    print(f"Balanced ternary range bytes >= {ternary}")
    check_wire(best)


if __name__ == "__main__":
    main()
