"""Independent arithmetic and exhaustive checks of Capacity/Trials.lean.

Run from the parent verify.sh. Only local standard-library code is used.
"""
from collections import Counter
from functools import lru_cache
import heapq
from itertools import combinations
from math import comb
from pathlib import Path
import sys

PERIOD = 345_600
CAP = 184_467_440_737
RETAINED = CAP - PERIOD * (6_000 + 8 * 7)


def subsidy(height):
    return 264_000 if height <= 2 * PERIOD else 6_000


def gate(h, previous, locked, mature, active, carry, award, room, bits):
    # Apply the comparisons to each charge, including both paths at zero.
    remaining = (-h) % PERIOD
    maximum = RETAINED - remaining * subsidy(h)

    def fits(amount):
        if not amount and not active:
            return True
        if amount and (mature is None or amount > mature):
            return False
        return (amount <= max(0, previous - locked)
                and carry + amount + subsidy(h) + award <= maximum)

    assert room == 0 or fits(room)
    assert not fits(room + 1)
    charges = (0, 1, 100, 120, 121, 130, 131, 150, 151, 200, room, room + 1)
    want = 0
    for charge in charges:
        want = 2 * want + fits(charge)
    assert want == bits


def draw(a, b, gross, real, first, fallback, passed, possible):
    def converted(v):
        return v * RETAINED // max(gross, RETAINED)

    def count(group, k):
        wins = total = 0
        for subset in combinations(group, k):
            total += 1
            if all(converted(v) <= 150 for v in subset):
                wins += 1
        return wins, total

    sizes = [200 if i % 11 == 9 else 151 if i % 11 == 4 else 120 for i in range(a + b)]
    assert (first, fallback) == (min(15, a), max(0, 15 - a))
    good_a, total_a = count(sizes[:a], first)
    good_b, total_b = count(sizes[a:], fallback)
    assert passed == good_a * good_b * (converted(real) <= 150)
    assert possible == total_a * total_b
    assert 0 <= passed <= possible


def large(bad, passed, possible, missed):
    assert (passed, possible) == (comb(1_000 - bad, 15), comb(1_000, 15))
    # Nearest permille, ties upward, with integer arithmetic.
    assert missed == ((possible - passed) * 2_000 + possible) // (2 * possible)


@lru_cache(maxsize=None)
def all_depths(n):
    """External path lengths with multiplicity over every ordered binary tree."""
    if n == 1:
        return (0,)
    return tuple(left + right + n
                 for i in range(1, n)
                 for left in all_depths(i)
                 for right in all_depths(n - i))


def minimum_depths():
    """Split a shallowest leaf each time. Check against all small trees."""
    queue = [0]
    depth = 0
    for n in range(1, 4_126):
        if n <= 11:
            assert depth == min(all_depths(n))
        yield depth
        level = heapq.heappop(queue)
        heapq.heappush(queue, level + 1)
        heapq.heappush(queue, level + 1)
        depth += level + 2


DEPTHS = list(minimum_depths())


def tree(n, maximum):
    assert 1 <= n <= len(DEPTHS)
    assert maximum == 16_500 * n - DEPTHS[n - 1]
    assert 3 * n <= 16_500 - (n - 1)


def shape(n, leaves, depth):
    assert n == leaves
    assert depth == DEPTHS[n - 1]


def equal(n, value, limits, gap):
    assert n in (16, 32)
    assert value == 10_000_000_000
    assert value % n == 0 and value // n >= 3
    assert limits == (value + n - 1) * n - DEPTHS[n - 1]
    assert limits - value == gap
    assert (RETAINED - PERIOD * 264_000) // (limits // n) == 9
    if n == 32:
        assert limits > CAP


def payment_records():
    live = [(8_000_000, 9_000_000)]
    fees = wider = tighter = copies = 0
    for i in range(320):
        inputs, outputs = [(1, 2), (1, 1), (2, 2), (2, 1)][i % 4]
        taken = live[:inputs]
        assert len(taken) == inputs
        fee = i % 7 + 1
        net = sum(a for a, _ in taken) - fee
        amounts = [net] if outputs == 1 else [net // 2, (net + 1) // 2]
        inherited = sum(b for _, b in taken) - fee
        ceiling = min(CAP, inherited)
        limit = [min(CAP, inherited + 500 * i), (ceiling + net) // 2, ceiling][i % 3]
        assert 0 < min(amounts) and sum(amounts) <= limit <= CAP
        live = [(a, limit) for a in amounts] + live[inputs:]
        fees += fee
        wider += max(limit - inherited, 0)
        tighter += max(inherited - limit, 0)
        copies += limit * (outputs - 1)
        money, bounds = map(sum, zip(*live))
        assert money + fees == 8_000_000
        assert bounds - money + tighter == 1_000_000 + wider + copies
        yield i, money, bounds, bounds - money, fees, wider, tighter, copies


def closing_records():
    h = PERIOD
    previous = PERIOD * 264_000
    gross = 10_000_000_000
    high = 15_000_000_000
    for k in range(12):
        h = (3 * PERIOD if h == 7 * PERIOD else h) + PERIOD
        charge = max(high, 6_000)
        assert gross <= charge <= previous
        created = charge + PERIOD * subsidy(h)
        assert created <= RETAINED
        assert previous + PERIOD * subsidy(h) <= CAP
        gross -= 2
        high = charge - 2
        only = sum(limit >= 10_000 for limit in [charge] + [6_000] * 15)
        all_sixteen = sum(limit >= 10_000 for limit in [charge] * 16)
        yield k, h, previous, charge, created, high, only, all_sixteen
        previous = created
    assert gross == 9_999_999_976 and high == 14_999_999_976


def path(length, fees, peak, after):
    total = top = 0
    bound = 10_000_000_000
    for j in range(length):
        fee = 2 + (17 * j + 11) % 9
        other = 10_000_000_000 + j * 32_971 % 117_083
        top = max(top, other + total)
        total += fee
        bound = max(bound, other) - fee
    assert (total, top, bound) == (fees, peak, after)
    assert after + fees == max(top, 10_000_000_000)


def release(h, i, tip, room, best):
    start = 3 * PERIOD if h == 7 * PERIOD and i else h
    assert tip == start + i
    optimistic = min(15_000_000_000, RETAINED - PERIOD * subsidy(start + 1))
    held = max(0, 60 - (i + 1)) * subsidy(h)
    assert best == optimistic
    assert room == min(optimistic, 15_000_000_000 - held)


def siblings(winners, possible, first, charge, remaining):
    assert (winners, possible) == (comb(15, 15), comb(16, 15))
    gross = 10_000_000_000 + 5_000_000_000
    assert first == 27_000_000_000 and charge == gross
    assert remaining == first - charge < charge
    assert remaining >= 10_000_000_000


def compare_signed(records):
    """Match each row of the signed v15 probe to the Lean projections."""
    path = Path(__file__).with_name("signed.txt")
    lines = path.read_text().splitlines()
    assert len(lines) == 14
    for i, line in enumerate(lines[:12]):
        label, *fields = line.split()
        assert label == "HORIZON"
        k, height, previous, charge, created, limit, value, size = map(int, fields)
        assert k == i
        assert records["million"][i][:6] == (k, height, previous, charge, created, limit)
        assert value == 10_000_000_000 - (i + 1) * 2 and size == 10_414
    _, _, initial, quote, left = records["siblings"][0]
    both = [(10_000_000_000, 5_000_000_000), (5_000_000_000, 10_000_000_000)]
    for line, amounts in zip(lines[12:], both):
        label, *fields = line.split()
        assert label == "SIBLINGS"
        first, second, charge, room = map(int, fields)
        assert (first, second) == amounts
        assert initial == charge + room and (charge, room) == (quote, left)


def main(source):
    checks = dict(gate=gate, draw=draw, large=large, tree=tree, shape=shape,
                  equal=equal, path=path, release=release, siblings=siblings)
    traces = dict(move=list(payment_records()), million=list(closing_records()))
    counts = Counter()
    recorded = {"million": [], "siblings": []}
    seen = set()
    for line in Path(source).read_text().splitlines():
        label, *fields = line.split()
        row = tuple(None if x == '-' else int(x) for x in fields)
        assert line not in seen, line
        seen.add(line)
        try:
            if label in traces:
                assert row == traces[label][counts[label]]
            else:
                checks[label](*row)
        except AssertionError as error:
            raise AssertionError(line) from error
        if label in recorded:
            recorded[label].append(row)
        counts[label] += 1
    assert counts == dict(gate=4_320, draw=1_368, large=8, tree=4_125, shape=135,
                          equal=2, move=320, million=12, path=65, release=244, siblings=1), counts
    print("Checked 51,840 charge decisions in 4,320 fixed contexts, including zero and missing maturity.")
    print("Enumerated 1,368 wallet catalogs and compared eight large draws with exact binomial counts.")
    print("Checked 320 split and merge steps, all binary shapes through 11 leaves and 4,125 sharp maxima.")
    print("Checked the 16- and 32-receipt limits, 65 linked paths and 12 closing notices for a million XAD.")
    print("Checked 244 maturity transitions and the shared limit on two receipts.")
    compare_signed(recorded)
    print("Matched the v15 signed fixture against both renewal orders and all twelve closing projections.")


if __name__ == "__main__":
    main(sys.argv[1])
