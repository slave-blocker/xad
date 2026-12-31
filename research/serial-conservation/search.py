#!/usr/bin/env python3
"""Independent finite checks of the integer examples. No cryptographic operations."""
from itertools import combinations, product
from math import gcd


def require(ok, message):
    if not ok:
        raise AssertionError(message)


def hall(rows):
    # Test every nonempty subset of debit *indices*, including identical rings.
    for size in range(1, len(rows) + 1):
        for subset in combinations(rows, size):
            if len(set().union(*subset)) < size:
                return False
    return True


def families(n, max_inputs):
    choices = tuple(
        tuple(i for i in range(n) if mask >> i & 1)
        for mask in range(1, 1 << n)
    )
    cases = matches = assignments = unique = aliases = 0
    values = tuple(1 + i * i for i in range(n))
    cap = sum(values)
    for count in range(max_inputs + 1):
        for rows in product(choices, repeat=count):
            cases += 1
            exists = False
            for paid in product(*rows):
                assignments += 1
                bound = tuple(i + 50 for i in paid)
                colliding = tuple(i // 2 for i in paid)
                once = len(set(bound)) == count
                require(once == (len(set(paid)) == count), rows)
                if len(set(colliding)) == count:
                    require(once, ("alias failure", rows))
                    aliases += 1
                if once:
                    exists = True
                    unique += 1
                    require(sum(values[i] for i in paid) <= cap, rows)
            require(hall(rows) == exists, rows)
            matches += exists
    print(f"sources={n} rows=0..{max_inputs} families={cases} feasible={matches} "
          f"infeasible={cases-matches} selections={assignments} distinct={unique} "
          f"distinct_with_key_aliases={aliases}")
    return cases, assignments


def receipt_splits(max_net):
    cases = extra = smallest = 0
    for net in range(2, max_net + 1):
        healthy = {(i, net - i) for i in range(1, net)}
        left = {x for x, _ in healthy}
        right = {y for _, y in healthy}
        for a, b in product(left, right):
            cases += 1
            if a + b > net:
                extra += 1
                smallest += a + b == net + 1
                require((a, net - a) in healthy and (net - b, b) in healthy, net)
                require((a, b) not in healthy, net)
    print(f"positive splits net=2..{max_net} independent_pairs={cases} "
          f"overdrawn_pairs={extra} one_atom_excess={smallest}")
    require(smallest == (max_net - 2) * (max_net - 1) // 2, smallest)
    # Bootstrap: exactly 16 fully overlapping payments and intact miner payout.
    net = 16500 - 1
    before, after = 60 * 264000, 61 * 264000
    for x, y, excess in [(8250, 8249, 0), (8249, 8250, 0), (8250, 8250, 1)]:
        total = before - 16 * 16500 + 15 * net + x + y + (264000 + 16)
        require(total == after + excess, total)
        print(f"receipt_pair=({x},{y}) credits={total} backing={after} gap={excess}")


def cuts():
    count = 0
    worst = 0
    # All triples up to a shared public balance and all possible reduced limits.
    for gross in range(1, 33):
        for kept in range(gross + 1):
            divisor = gcd(kept, gross)
            for x in range(gross + 1):
                for y in range(gross - x + 1):
                    for z in range(gross - x - y + 1):
                        amounts = x, y, z
                        total = sum(v * kept // gross for v in amounts)
                        single = sum(amounts) * kept // gross
                        reduced = sum(v * (kept // divisor) // (gross // divisor)
                                      for v in amounts)
                        require(total == reduced and 0 <= total <= single <= kept, amounts)
                        worst = max(worst, single - total)
                        count += 1
    require(worst == 2, worst)
    print(f"three_credit_cuts={count} largest_floor_gap={worst}")


def schedules():
    period = 345600
    capacity = 184467440737
    rotation = 7 * period
    limit = capacity - 6000 * period - 8 * rotation
    require(limit == 182374487137, limit)
    require(8 * capacity == 1475739525896, capacity)
    # Aggregate full migration at the first opportunity in this arithmetic
    # stress model. Timing, required fees and proof issuance are out of scope.
    before = 0
    height = 0
    high = issued = losses = wraps = seals = 0
    peak = 0
    for _ in range(11 * period + 1):
        if height == rotation:
            height = 3 * period
            wraps += 1
        height += 1
        start = height <= 2 * period
        high += start
        mint = 264000 if start else 6000
        issued += mint
        gross = before + mint
        after = gross
        if height % period == 0:
            seals += 1
            after = min(gross, limit)
        losses += gross - after
        require(after <= capacity and issued == after + losses, height)
        before = after
        peak = max(peak, gross)
    require(high == 2 * period and wraps == 2 and seals == 11, height)
    print(f"arithmetic_steps={11*period+1} seals={seals} wraps={wraps} "
          f"high_subsidies={high} peak_gross={peak} last_stock={before}")


if __name__ == "__main__":
    counts = [families(3, 5), families(4, 4)]
    print(f"families_total={sum(c[0] for c in counts)} "
          f"selections_total={sum(c[1] for c in counts)}")
    receipt_splits(128)
    cuts()
    schedules()
    print("All independent integer checks passed.")
