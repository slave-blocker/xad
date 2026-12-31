"""Independent integer checks against the Lean executable fixtures.

Run via verify.sh. Only the Python standard library is needed.
All bands are inclusive. No payment proof or ledger is manufactured here.
"""
from collections import Counter
from itertools import combinations
from math import prod
from pathlib import Path
from random import Random
import sys

C = 184_467_440_737
P = 345_600
BONUS = 8 * 7 * P
L = C - 6_000 * P - BONUS
EARLY = P * 264_000
TAIL = P * 6_000
THRESHOLDS = (0, 1, 375, 16_500, C)
RNG = Random(20261231)


def ceildiv(x, d):
    return -(-x // d)


def loss_price(gross, x):
    return x * L // max(gross, L)


def prices(low, high, g):
    """Sum across [low, high] with Euclidean quotient reduction."""
    count, slope, offset, d = high - low + 1, L, low * L, max(L, g)
    total = 0
    steps = 0
    while True:
        steps += 1
        whole, slope = divmod(slope, d)
        shift, offset = divmod(offset, d)
        total += count * (count - 1) // 2 * whole + count * shift
        area = slope * count + offset
        assert steps <= 76 and max(area, total) < 2**128
        if area < d:
            return total
        count, offset = divmod(area, d)
        slope, d = d, slope


def population(records, k):
    """A multiset of record intervals, with no known spent positions."""
    size = sum(records.values())
    assert 0 <= k <= size
    if not k:
        return (0, 0)
    lo = k * min(a for a, _ in records)
    hi = k * max(b for _, b in records)
    for t in THRESHOLDS:
        lower = sum(min(a, t)*n for (a, _), n in records.items())
        upper = sum(max(0, b-t)*n for (_, b), n in records.items())
        lo = max(lo, lower-(size-k)*t)
        hi = min(hi, upper+k*t)
    return lo, hi


def measured(count, value):
    """A group of public payouts, with one amount per slot."""
    return Counter({(value, value): count})


def expect(actual, name, *expected):
    words = ' '.join(map(str, expected)).split()
    if actual.pop(name) != words:
        raise AssertionError(f'Unexpected Lean result for {name}. Expected {words}')


def offsets(actual):
    """Compare endpoints to every possible deduction in short intervals."""
    rng = Random(1977)
    def loss(g, x):
        return x - loss_price(g, x)

    g = L+11_052_329
    assert {loss(g, x) for x in range(1, 16_503)} == {1}
    assert {loss(g+1, x) for x in range(1, 16_503)} == {1, 2}
    deductions = []
    for i in range(16):
        costs = {loss(g, x) for x in range(16_000*i+15_950, 16_000*(i+1)+1)}
        assert costs == {i+1}
        deductions.append(costs.pop())
    expect(actual, "deductions", *deductions, "true false false false false true")
    count = 0
    for d in [L-1, L, L+1, g, g+1, C]:
        for _ in range(1200):
            lo = rng.choice([0, 1, rng.randrange(16503), rng.randrange(C+1)])
            hi = min(C, lo+rng.randrange(201))
            all_losses = {loss(d, x) for x in range(lo, hi+1)}
            assert (loss(d, lo) == loss(d, hi)) == (len(all_losses) == 1)
            assert all_losses == set(range(loss(d, lo), loss(d, hi)+1))
            if d > L and lo == 0 < hi:
                assert len(all_losses) > 1
            count += 1
    print(f'Checked {count:,} deduction intervals, a 16-member ring with 16 different offsets and rejection cases.')


def payable(actual):
    expect(actual, "payable", "false true false true false")
    rng = Random(107)
    checks = 0
    for g in [L, L+1, L+11_052_329, L+11_052_330, C]:
        for _ in range(1200):
            lo = rng.choice([0, rng.randrange(C), rng.randrange(16502)])
            hi = min(C, lo+rng.randrange(301))
            fee = rng.choice([2, max(2, loss_price(g, lo)-1), rng.randrange(300)])
            top = rng.choice([fee+C, max(fee+1, loss_price(g, hi)-5), fee+rng.randrange(1, 200)])
            end = max(lo, min(hi, ceildiv((top+1)*g, L)-1))
            start = min(end, max(lo, ceildiv((fee+1)*g, L)))
            offset = end-loss_price(g, end)
            ok = start-loss_price(g, start) == offset
            prices = [(x,loss_price(g,x)) for x in range(lo,hi+1)]
            valid = [(x,y) for x,y in prices if fee < y <= top]
            assert ok == (len({x-y for x,y in valid}) <= 1)
            if ok:
                assert valid == [(x,x-offset) for x,_ in prices if fee < x-offset <= top]
            checks += 1
    print(f'Compared {checks:,} fee-aware deduction decisions to exhaustive positive payments.')


def ceiling(actual):
    expect(actual, "ceilings", C,L-1,16500,16499,86)
    rng = Random(765)
    levels = {L+1, L+11_052_329, L+11_052_330, C}
    levels.update(rng.randint(L+1, C) for _ in range(10_000))
    for g in levels:
        boundary = L//(g-L)
        assert 87 <= boundary <= C-2
        assert loss_price(g,boundary) == boundary-1
        assert loss_price(g,boundary+1) == loss_price(g,boundary+2) == boundary
        # Independently locate the first deduction of two by binary search.
        lo, hi = 1, C
        while lo < hi:
            mid = (lo+hi)//2
            if mid-loss_price(g,mid) >= 2:
                hi = mid
            else:
                lo = mid+1
        assert lo == boundary+2
    print(f'Located the exact common deduction ceiling independently for {len(levels):,} reduction levels.')


def availability(actual):
    """Compress the repeated reward records by amount, with multiplicity."""
    n = 345_212*16 + 7
    day = 60 + 345_212 + 1
    expect(actual, 'calendar', n, P+day+1, 2*P, P-day)
    expect(actual, 'headroom', L-EARLY, L-TAIL, L-TAIL-BONUS)
    assert 2*EARLY <= C and divmod(L-EARLY, 16_500) == (n, 3637)
    assert n < P*16 - 16
    # The first period spends one share, pays a one-atom fee and adds
    # two split children. The final miner receives the additional atom.
    old = Counter({(16_500, 16_500): 16*P-1, (16_501, 16_501): 1, (0, 16499): 2})
    assert sum(old.values()) == 16*P+2
    total_old = 16*P + 1
    prior_limits = population(old, total_old-n-1)
    assert 3 + EARLY + n*16500 == L-3634
    for wait in range(P-day):
        d = day + wait + 1
        future = (P-d)*264000
        stock = EARLY + d*264000
        low = stock-prior_limits[1]
        high = stock-prior_limits[0]
        for x in (3637, 3638):
            proposed = d*264000 + (n-1)*16500 + x + 16500
            assert low <= proposed <= high
            assert proposed + future == L + x-3637
        assert low + future <= L < high + future
    losses = Counter()
    prices_seen = Counter()
    for x in range(3,16499):
        g = EARLY + n*16500 + x
        loss = max(0, g-L)
        price = loss_price(g,16498)
        assert price == (16498 if x <= 3637 else 16497)
        if loss:
            assert loss+3637 == x
        losses[loss] += 1
        prices_seen[price] += 1
        if x in (3,3637,3638,16498):
            expect(actual, f'edge{x}', g, loss, price)
    assert prices_seen == {16498: 3635, 16497: 12861}
    assert len(losses) == 12862 and losses[0] == 3635
    print('Checked 327 blocked positions and all 16,496 amounts in the cutoff family.')


def overlap_checks(actual):
    ring = [30000]+[16500]*15
    pairs = [(i,j) for i in range(16) for j in range(16) if i != j]
    values = Counter(ring[i]+ring[j] for i,j in pairs)
    assert values == {33000: 210, 46500: 30}
    assert sum((ring[i]-2)*(ring[j]-2) for i,j in pairs) == 72_005_850_960
    # The extra 30,000-atom record is not in either ring. The sum of
    # per-row maxima can charge the first high occurrence twice.
    for name, lower in [('overlap', min(values)), ('hidden', 6)]:
        base = L-max(values)
        loose = max(ring)*2
        cap = 2*16500+sum(max(0,x-16500) for x in ring)
        assert cap == max(values) < loose
        expect(actual, name, base+lower, base+loose, base+lower, base+cap, 'false', 'true')
    # Enumerate independently selected record occurrences, including ties,
    # and compare the true extrema to the best threshold certificates.
    rng = Random(8801)
    checks = 0
    for _ in range(160):
        xs = [rng.randrange(18) for _ in range(rng.randrange(1,11))]
        for k in range(len(xs)+1):
            sums = [sum(t) for t in combinations(xs,k)]
            least = max(k*p-sum(max(p-x,0) for x in xs) for p in range(19))
            most = min(k*p+sum(max(x-p,0) for x in xs) for p in range(19))
            assert (least,most) == (min(sums),max(sums))
            checks += 1
    print(f'Checked all 240 position pairs and {checks:,} exhaustive minimum/maximum problems.')


def signed_sizes():
    data = Path(__file__).with_name('signed-sizes.txt').read_text().splitlines()
    want = {'plain-1x1': (11224,8728), 'plain-1x2': (16039,13114),
            'plain-2x1': (15287,11590), 'plain-2x2': (20103,15977),
            'solo-0': (11368,8728)}
    for excess in (1,100,C-L):
        want[f'solo-{excess}'] = (16641,13689)
    for line in data:
        if not line.startswith('WIRE ') or line.startswith('WIRE case '):
            continue
        _, name, *sizes = line.split()
        n, funding, *parts = map(int,sizes)
        assert (n,funding) == want.pop(name)
        assert n == funding + sum(parts)
    assert not want and any('1 passed; 0 failed' in line for line in data)
    print('Reconciled the eight recorded v14 signed-size breakdowns. Run wire.sh to sign again.')


def check_cases(actual):
    def seal(name, h, start, free, imports, current_left, receipt=True, reward_ok=True):
        # General reference formula. "start" already includes today's issuance and burn.
        a, b = max(imports[0], start-free[1]), min(imports[1], start-free[0])
        assert a <= b
        exp = max(free[0], start-b), min(free[1], start-a)
        reduction = max(0, a-L), max(0, b-L)
        post = (h, min(a, L), min(b, L), 0, 0, current_left, 0, 0,
                0 if b <= L else max(0, current_left-1))
        strict = (a == b or b <= L) and reward_ok
        # These fixtures have at least one positive record. The sole
        # ambiguous all-positive case is separately checked by direct floors.
        more = strict or (a > L and receipt and reward_ok)
        expect(actual, name, a, b, *exp, *reduction,
               *(post if strict else ('reject',)), *(post if more else ('reject',)))

    h = 3*P
    initial = Counter({(1, 16_499): 16, (EARLY-160_000, EARLY-160_000): 1})
    seal('first', 2*P, 2*EARLY, population(initial, 16), (EARLY+3, EARLY+16_499), 49)
    old = Counter({(3, 20): 16})
    free = population(old, 15)
    for x in range(3, 21):
        # With one chosen value x, distribute the rest among 15 receipts.
        assert 15*3 <= 160-x <= 15*20
        a, r = divmod(L-6000, 32)
        values = [a+1]*r + [a]*(32-r) + [375]*15 + [377, x-2]
        assert sum(values) == L+x
        assert all(loss_price(L+x, t) == t-1 for t in values)
        assert L-sum(loss_price(L+x, t) for t in values) == 49-x
    seal('priced', h, L+160, free, (L+3, L+20), 49)
    seal('crossing', h, L+150, free, (L-7, L+10), 49)
    seal('quote', h, L+150, free, (L-7, L), 49)
    seal('wrong_reward', h, L+150, free, (L-7, L), 49, reward_ok=False)
    seal('cleared', h, L+150, (0, 0), (L-10+16*3, L-10+16*20), 64)
    # 3+1 payment fees of which 1 burned, independently earned award 20.
    assert 6003 + 1 == 6000 + (3+1)
    for label, valid in [('split_merge_burn', True), ('wrong_entitlement', False)]:
        seal(label, h, TAIL+819, (800, 800), (TAIL+19, TAIL+19), 49, reward_ok=valid)
    for name, margin in [('overspend_award', 19), ('exact_award', 20)]:
        now = 6000 + BONUS - margin + 6019
        net = L + now
        post = (2*P+2, net, net, now, now, 32, 49, 0, 0)
        expect(actual, name, now, now, 0, 0, 0, 0, *(post*2 if margin == 20 else ('reject',)*2))
    expect(actual, 'wrap', 6000, 6000, 0, 0, 0, 0, *((3*P+1, 6800, 6800, 6000, 6000, 80, 16, 0, 0)*2))
    expect(actual, 'out_of_order', TAIL, TAIL, 0, 0, 0, 0, 'reject', 'reject')
    expect(actual, 'resume', 2, 528000, 528000, 528000, 528000, 0, 33, 0, 0, prices(0, C, L+1))
    print('Compared both Lean evaluators with Python on 12 cases and pruned replay.')
    print('The 10-atom solo quote passed. A straddling unquoted interval failed.')
    print('Full clearance gave 150 atoms of exact reduction and no expiry in the stress fixture.')


def reservation_checks(logs):
    # The numerical guard accepts exactly when the entire 20-atom upper
    # bound fits. Reject a quote, absent or repeated references, duplicate
    # ring positions, a fee leaving zero net, and the wrong payout.
    allowed = [gap >= 20 for gap in (19, 20, 21)] + [False] * 6
    expect(logs, "reserveGuard", *(str(x).lower() for x in allowed))
    fees = [2, 5]
    reserved = 2 * 200
    expect(logs, "reservePair", reserved, 40000 - reserved, 6000 + reserved,
           14, *(200 - f for f in fees), "true")
    for g in [L-1, L, L+1, L+11052330, C]:
        largest = max(16500 + i*i for i in range(16))
        expect(logs, f"restore{g}", loss_price(g, largest), 2, loss_price(g, 98),
               4, loss_price(g, 365))
    # Independently assign the same two public rings to distinct owners.
    # After the cut, the unused part of the bound is still only backing.
    cases = 0
    for a in range(100, 116):
        for b in range(100, 116):
            if a == b:
                continue
            gross = a+b
            deposited = a-fees[0]+b-fees[1]
            miner = 6000+sum(fees)
            old, new = 40000-gross, deposited+miner
            assert old + new == 40000 + 6000
            assert new <= 6000 + reserved
            assert old - (40000 - reserved) == (6000 + reserved) - new
            cases += 1
    assert cases == 240
    print(f'Checked nine reservation decisions, {cases} distinct pairs and five restore prices.')


def direct_cases():
    # Value ranges near the retention limit, including one-atom discontinuities.
    tested = 0
    for a in range(L-6, L+8):
        for b in range(a, L+10):
            for x in (0, 1, 2, 375, 16502, L-2, C-11):
                for length in (1, 4, 12):
                    y = x+length-1
                    same = prices(x, y, a) == prices(x, y, b)
                    direct = all(len({loss_price(d, v) for d in range(a, b+1)}) == 1
                                 for v in range(x, y+1))
                    assert same == direct
                    tested += 1
    for _ in range(5_000):
        d = RNG.randint(L-100, C)
        x = RNG.randint(0, C-400)
        y = x + RNG.randrange(400)
        assert prices(x, y, d) == sum(loss_price(d, n) for n in range(x, y+1))
        tested += 1
    for maximum in (375, 16500, 16502):
        threshold = L // (maximum-1)
        assert loss_price(L+threshold, maximum) == maximum-1
        assert loss_price(L+threshold+1, maximum) < maximum-1
    assert (L // 16501) == 11_052_329
    print(f'Checked {tested:,} floor sums or price-stability decisions by direct enumeration.')


def sublists():
    examined = 0
    for _ in range(180):
        def draw():
            x = RNG.choice([0, 1, 3, 375, 16_500, 300_000])
            return x, x + RNG.randrange(31)
        rows = [draw() for _ in range(RNG.randint(1, 9))]
        for k in range(len(rows)+1):
            bound = population(Counter(rows), k)
            for chosen in combinations(rows, k):
                assert bound[0] <= sum(a for a, b in chosen)
                assert bound[1] >= sum(b for a, b in chosen)
                examined += 1
    for n in range(1, 65):
        for k in range(n+1):
            assert population(Counter({(3, 20): n}), k) == (3*k, 20*k)
    print(f'Checked {examined:,} hidden surviving sublists plus all homogeneous groups up to 64.')


def inverse(last, legs):
    lo, hi = last
    for a, b, fee, denom in reversed(legs):
        d = max(L, denom)
        lo = max(a, fee + max(1, ceildiv(lo*d, L)))
        hi = min(b, fee + ceildiv((hi+1)*d, L)-1)
    return lo, hi


def forward(last, legs, value):
    for lo, hi, fee, denom in legs:
        if not (lo <= value <= hi and fee < value):
            return False
        value = loss_price(denom, value-fee)
    return last[0] <= value <= last[1]


def linked():
    count = 0
    for _ in range(1200):
        last = RNG.randrange(0, 30), RNG.randrange(30, 151)
        legs = [(RNG.randrange(0, 25), RNG.randrange(30, 151),
                 RNG.randrange(2, 12), RNG.choice([0, L, L+1, C, RNG.randrange(L, C)]))
                for _ in range(RNG.randrange(0, 13))]
        low, high = inverse(last, legs)
        for value in range(151):
            assert (low <= value <= high) == forward(last, legs, value)
            count += 1
    assert inverse((1, C), [(3, 16498-2*i, 2, L) for i in range(12)]) == (25, 16498)
    assert inverse((1, C), [(8193, 16384, 2, 0)]*2+[(3, 8192, 2, 0)]) == (8195, 8196)
    print(f'Compared {count:,} linked starting values to the exact inverse bounds.')


def solo_history(logs):
    # Histogram of *all issued records*, retaining spent decoys.
    # It exactly mirrors the Families.Linked numerical fixture by period.
    old = measured(P*16 - 1, 16_500) + measured(1, 16_501)
    old.update({(0, 16_499): 2})
    live = P*16 + 1
    stock = EARLY, EARLY
    carried = 0, 16_499
    previous_budget = EARLY
    height = P
    trace = []
    for period_no in range(1, 13):
        subsidy = 264_000 if period_no == 1 else 6000
        mining = P * subsidy
        decoy = 16_500 if period_no <= 2 else 375
        row = max(3, min(carried[0], decoy)), max(carried[1], decoy)
        carried = row[0]-2, row[1]-2
        height = (3*P if height == 7*P else height) + P
        budget = mining + row[1]
        assert row[1] <= previous_budget and budget <= L
        expect(logs, f"close{period_no-1}", height, previous_budget,
               row[1], budget, carried[1])
        previous_budget = budget
        free = population(old, live-1)
        pre = stock[0]+mining, stock[1]+mining
        stock = max(mining+row[0], pre[0]-free[1]), min(mining+row[1], pre[1]-free[0])
        assert stock[0] <= stock[1] <= L and pre[1] <= C
        assert stock[1] <= budget
        trace.append((mining, row, stock, budget))
        share = subsidy//16
        old = measured(P*16-1, share) + measured(1, share+2)
        old[carried] += 1
        live = P*16+1
    final = set()
    for initial in range(25, 16_499):
        amount = initial
        spent = 0
        pool = authorized = EARLY
        assert initial + (16_499-initial) + 1 == 16_500
        for mining, row, stock, budget in trace:
            assert row[0] <= amount <= row[1]
            authorized += mining
            spent += pool-amount
            pool = amount + mining
            assert authorized == pool+spent and stock[0] <= pool <= stock[1]
            assert budget - mining == row[1]
            assert budget - pool == row[1] - amount
            amount -= 2
            assert amount > 0
        assert pool == TAIL + initial-22
        final.add(pool)
    assert final == set(range(2_073_600_003, 2_073_616_477))
    print(f'12 solo renewals, {13*P:,} master heights, {len(final):,} distinct final stocks.')
    assert previous_budget == 2_073_616_480 and carried[1] == 16_478
    print(f'Last public stock {stock}, realized subset {min(final)}..{max(final)}.')
    print(f'All 12 compressed closing checks passed. Last reservation budget {previous_budget:,}.')
    # This separate route check uses no fees besides one on each
    # ordinary split and two on the independent solo.
    for j in range(16):
        for x in range(5, 376):
            chosen = [0 if i == j else j if i == 0 else i for i in range(16)]
            assert set(chosen) == set(range(16))
            values = [x]+[375]*15
            for i, index in enumerate(chosen):
                a, b = (x-2, 1) if i == j else (111, 263)
                assert a+b+1 == values[index] and a >= 3 and b >= 1
    print('All 16 positions matched the same local numerical sheets for 371 input values each.')


def backing_and_credit():
    # Exhaust small positive receipts with a two-atom fee. The coarse
    # test gives an upper limit but only one credit has exact balance.
    cases = 0
    for limit in range(3, 65):
        for gross in range(3, limit+1):
            possible = [credit for credit in range(1, limit+1) if credit+2 <= limit]
            assert [x for x in possible if x+2 == gross] == [gross-2]
            assert [x+2-gross for x in possible if x+2 >= gross] == list(range(limit-gross+1))
            cases += 1
    # Include the last master, earlier reservations and paid checkpoints.
    # A reduction is possible only when the period imported nothing.
    for issuance in [TAIL, TAIL+20, EARLY, L-200, L, L+1, L+BONUS]:
        for prior in [0, 100, 200_000-200]:
            for last in [0, 200, 400]:
                total = prior + last
                if total and issuance + total > L:
                    continue
                created = issuance + total
                closing = min(L, created)
                assert created - (issuance+prior) == last
                assert max(0, closing-issuance) == total
    print(f'Checked {cases:,} pairs of gross amounts and limits plus closing recovery at the cap.')


def schedule():
    # Exhaust all 2,419,201 physical tip labels, including the wrap.
    def rate(tip):
        return 264000 if 0 < tip <= 2*P else (0 if tip == 0 else 6000)

    def reserve(tip):
        return (2*P-tip)*264000 if tip < 2*P else (P-tip % P)*6000

    def due(h):
        return (-h % P)*rate(h)

    for t in range(7*P+1):
        next_tip = t+1 if t < 7*P else 3*P+1
        assert (reserve(t) >= rate(next_tip) + reserve(next_tip) or
                (next_tip % P == 0 and L+reserve(next_tip) <= C))
        assert rate(next_tip)+due(next_tip) <= reserve(t)
        if t % P:
            assert due(t) == rate(next_tip)+due(next_tip)
    assert divmod(L-EARLY, 16_500) == (5523399, 3637)
    assert 2*EARLY-L == 102_312_863
    for m, depth, bound in [(1, 0, 16498), (607, 10, 10014892), (5523734, 23, L-EARLY)]:
        assert m <= 2**depth
        raised = 16_500*m - (m-1)
        assert min(raised-2, L-EARLY) == bound
        assert raised == bound + (raised-bound-1) + 1
    print(f'Checked all {7*P+1:,} physical tips, the height wrap and three merge budgets.')


def legacy(n):
    p = 1
    out = []
    while p*6 <= n:
        out.append((5, p))
        p *= 6
    r = n-p
    if p < r <= 4*p and r % 4 == 0:
        out.append((4, r//4))
    else:
        while p < n:
            step = min(p, n-p)
            out.append((1, step))
            p += step
    return out


def uniform(n):
    if n < 73:
        return legacy(n)
    p = min(6**14, n-2-(n-3) % 5)
    w = min(p, n-p-1)
    rev = [(1, n-p-w), (1, w)]
    for k in reversed(range(14)):
        q = min(6**k, p-5)
        rev.append((5, (p-q)//5))
        p = q
    assert p == 1
    return rev[::-1]


G1, G2 = [55], [55, 27]
SELECTOR = 7*G1 + 8*G2 + 15*(G2+G1) + G1 + 4*G2 + 4*G1


def fields(plan, columns=1):
    out = []
    for d, _ in plan:
        count = 1 if d == 1 else 2
        out.extend(count*G1 + count*G2)
    return 2*G2 + 6*G1 + columns*(out+G2)


def packed(heads):
    return 47*len(heads) + sum(ceildiv((prod(heads[i:i+19])-1).bit_length(), 8)
                               for i in range(0, len(heads), 19))


def layouts(samples):
    assert uniform(C) == legacy(C)
    assert packed(SELECTOR+fields(legacy(C), 2)) == 13_114
    converted = 2*G1 + fields(uniform(C))
    for n, (plain, adjusted, entries) in samples.items():
        spec = uniform(n)
        assert entries == spec
        assert plain == packed(SELECTOR+fields(spec))
        assert adjusted == packed(converted+SELECTOR+fields(spec))
    ns = set(range(1, 4097))
    ns.update(RNG.randint(1, C) for _ in range(12000))
    ns.update(samples)
    for k in range(15):
        ns.update(n for n in range(6**k-3, 6**k+5) if 0 < n <= C)
    for n in ns:
        plan = uniform(n)
        width = 1
        for d, w in plan:
            assert d in (1, 4, 5) and 1 <= w <= width
            width += d*w
        assert n == width
        if n >= 73:
            assert [d for d, _ in plan] == [5]*14 + [1, 1]
        size = packed(SELECTOR+fields(plan))
        adj = packed(converted+SELECTOR+fields(plan))
        assert size <= 8728 and adj <= 13689
        if n >= 73:
            assert (size, adj) == (8728, 13689)
        values = range(n) if n < 256 else [0, 1, n-2, n-1, RNG.randrange(n)]
        for x in values:
            for d, w in reversed(plan):
                x -= min(d, x//w)*w
            assert x == 0
    assert packed(SELECTOR+fields(legacy(16382))) == 6153
    print(f'Checked {len(ns):,} digit plans and {len(samples)} Lean layout vectors.')
    print('Pinned v14 funding fields only, in bytes: one column 8,728, with prior conversion 13,689, dual 13,114.')


def read_trials(path):
    logs, widths = {}, {}
    for line in path.read_text().splitlines():
        name, *data = line.split()
        if name == 'width':
            n, raw, adjusted = map(int, data[:3])
            assert n not in widths
            weights = [tuple(map(int, p.split('*'))) for p in data[3].split(',')] if len(data) > 3 else []
            widths[n] = (raw, adjusted, weights)
        else:
            assert name not in logs
            logs[name] = data
    assert len(widths) == 15
    return logs, widths


if __name__ == '__main__':
    if not __debug__:
        raise SystemExit('Checks require Python assertions.')
    logs, widths = read_trials(Path(sys.argv[1]))
    reservation_checks(logs)
    ceiling(logs)
    payable(logs)
    offsets(logs)
    availability(logs)
    overlap_checks(logs)
    signed_sizes()
    check_cases(logs)
    direct_cases()
    sublists()
    linked()
    solo_history(logs)
    backing_and_credit()
    assert not logs, logs
    schedule()
    layouts(widths)
    print('All independent integer checks passed.')
