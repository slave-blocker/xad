"""Deterministic monetary experiments only. Coordinates are transparent test integers."""

from dataclasses import dataclass, field
from itertools import product
from random import Random

Q = 0x73EDA753299D7D483339D80809A1D80553BDA402FFFE5BFEFFFFFFFF00000001
C = 184_467_440_737
P = 345_600
LIMIT = C - P * 6000 - 8 * 7 * P
ZERO = (0, 0)
rng = Random(541)


def plus(a, b):
    return ((a[0] + b[0]) % Q, (a[1] + b[1]) % Q)


def bind(amount, mask):
    return (5 * mask % Q, (amount + 13 * mask) % Q)


def cut(gross, value):
    return value if gross <= LIMIT else value * LIMIT // gross


def rejects(call):
    try:
        call()
    except ValueError:
        return
    raise AssertionError("invalid case accepted")


@dataclass(frozen=True)
class Lane:
    tag: tuple
    effective: int
    net: int
    fee: int
    mask: int
    lo: int
    hi: int

    @property
    def target(self):
        return plus(bind(self.net, self.mask), bind(self.fee, 0))


def lane(tag, value, fee=2, ceiling=16384):
    return Lane(tag, value, value - fee, fee, rng.randrange(Q), fee + 1, ceiling)


@dataclass
class Scanner:
    endpoint: tuple = ZERO
    low: int = 0
    high: int = 0
    markers: set = field(default_factory=set)

    def append(self, lanes, blanket=False):
        # The effective amount, fee and equation stand for validated lane evidence.
        if len(lanes) not in (1, 64):
            raise ValueError("shape")
        tags = {row.tag for row in lanes}
        if len(tags) != len(lanes) or tags & self.markers:
            raise ValueError("reuse")
        end, lo, hi = self.endpoint, self.low, self.high
        for row in lanes:
            if not (0 < row.net and row.fee >= 2 and
                    row.net + row.fee == row.effective <= C):
                raise ValueError("unbalanced lane")
            if not blanket:
                # Transparent stand-in for the interpreted shifted digit equations.
                offset = row.net + row.fee - row.lo
                slack = row.hi - row.net - row.fee
                if not (0 < row.lo <= row.hi <= C and
                        0 <= offset < C and 0 <= slack < C):
                    raise ValueError("outside range")
                lo += row.lo
                hi += row.hi
            end = plus(end, row.target)
        if blanket:
            hi += C
        self.endpoint, self.low, self.high = end, lo, hi
        self.markers.update(tags)


@dataclass(frozen=True)
class View:
    minimum: int
    maximum: int
    low: int = 0
    high: int = 0

    def advance(self, lo, hi, issue, burn, due, at_cut=False):
        # Reference scanner after ordinary validation. No exact migration input.
        if not (0 <= lo <= hi <= 128*C and burn <= self.maximum and
                self.maximum + issue + due <= C):
            raise ValueError("unfunded")
        a = max(0, self.minimum + issue - burn)
        b = self.maximum + issue - burn
        x = max(0, self.low + lo + issue - burn)
        y = min(self.high + hi + issue - burn, b)
        if x > y or (x != y and y + due > LIMIT):
            raise ValueError("ambiguous reduction")
        if at_cut:
            if due:
                raise ValueError("calendar")
            return View(min(x, LIMIT), min(y, LIMIT)), max(0, y - LIMIT)
        return View(a, b, x, y), 0


def check_rejection():
    from dataclasses import replace
    scan = Scanner()
    first = lane((0, 1), 33)
    head = [lane((0, i), 110) for i in range(2, 66)]
    for error in (replace(first, net=first.net + 1), replace(first, fee=1),
                  replace(first, net=0, effective=2), replace(first, hi=32),
                  replace(first, lo=34), replace(first, hi=C+1)):
        rejects(lambda: scan.append([error]))
    rejects(lambda: scan.append(head[:-1]))
    rejects(lambda: scan.append(head[:-1] + head[:1]))
    scan.append([first])
    old = scan.endpoint
    rejects(lambda: scan.append([first]))
    rejects(lambda: scan.append(head[:-1] + [first]))
    assert scan.endpoint == old and scan.markers == {first.tag}
    scan.append(head)
    masks = sum(row.mask for row in [first]+head)
    assert scan.endpoint == bind(33 + 64*110, masks)
    assert scan.endpoint != bind(34 + 64*110, masks)
    broad = Scanner()
    broad.append([first], blanket=True)
    broad.append(head, blanket=True)
    assert broad.endpoint == scan.endpoint and broad.low == 0
    print("Bad lanes, malformed bands, invalid shapes, reuse and one extra atom checked.")


def ordinal_tests():
    count = 0
    for a, b, x, fee in product(range(13), repeat=4):
        y = a + b - x - fee
        if y < 0:
            continue
        def ranks(widths):
            return [(slot, i) for slot, w in enumerate(widths) for i in range(w)]
        src, dst = ranks([a, b]), ranks([x, y, fee])
        routes = dict(zip(dst, src, strict=True))
        assert len(routes) == len(set(routes.values())) == a + b
        count += 1
    print(f"{count} exact rank transports including empty spans, splits, merges and fees.")


def histories(chosen):
    # Same ordinary shapes, same 64 ferry values, different solo and total.
    values = [chosen] + [8000 + i for i in range(64)]
    change = [16500 - x - 2 for x in values]
    merged = change[0] + change[1] - 2
    assert min(change) > 0
    assert sum(values) + sum(change[2:]) + merged + 132 == 65 * 16500
    opening = P * 264_000
    view = View(opening, opening)
    issued = opening
    losses = 0
    reports, solos, totals = [], [], []
    for period in range(2, 14):
        subsidy = 264_000 if period == 2 else 6000
        # A hypothetical authorized, in-room checkpoint award.
        prover, burn, registration = 20, 64, 128
        issue = P * subsidy + prover
        scan = Scanner()
        rows = [lane((period - 1, i), x) for i, x in enumerate(values)]
        scan.append(rows[:1])
        mid, _ = view.advance(scan.low, scan.high, 100*subsidy + prover, burn,
                              (P-100)*subsidy)
        # Restart from validated state. No private opening required.
        restart = Scanner(scan.endpoint, scan.low, scan.high, scan.markers.copy())
        for node in (scan, restart):
            node.append(rows[1:])
        assert scan == restart
        gross = sum(values)
        assert scan.endpoint == bind(gross, sum(r.mask for r in rows))
        assert scan.low <= gross <= scan.high
        fees = registration + sum(r.fee for r in rows)
        miner = P * subsidy + fees - burn
        assert miner + prover + burn == issue + fees
        before = issue + gross - burn
        assert before == miner + prover + sum(r.net for r in rows) - registration
        expired, reduced = opening - gross, max(0, before - LIMIT)
        kept = before - reduced
        assert kept + reduced + burn - issue == opening - expired == gross
        issued += issue
        losses += burn + expired + reduced
        assert issued == kept + losses
        # Remaining masters and the ferry condensed into one suffix.
        view, reduction = mid.advance(scan.low-3, scan.high-16384,
                                      (P-100)*subsidy, 0, 0, True)
        assert view.minimum <= kept <= view.maximum and reduction == reduced
        assert view.maximum - kept <= scan.high - scan.low
        reports.append((mid, view, issue, fees, burn, reduction, scan.low, scan.high))
        solos.append(values[0])
        totals.append(gross)
        values = [cut(before, r.net) for r in rows]
        opening = kept
    return reports, solos, totals


def recurrence():
    a, x, u = histories(5300)
    b, y, v = histories(8100)
    assert a == b
    assert all(r != s for r, s in zip(x, y, strict=True))
    assert all(r != s for r, s in zip(u, v, strict=True))
    print(f"{len(a)} repeated solo + 64-member periods, same integer reports.")
    print(f"Solo {x[0]} vs {y[0]}, totals {u[0]} vs {v[0]}, last solo {x[-1]} vs {y[-1]}.")
    print(f"Final public backing interval [{a[-1][1].minimum}, {a[-1][1].maximum}].")
    # Same observations even with no other renewal, for the selected range.
    count = sum(all(3 <= initial - 2*i <= 16384 for i in range(12))
                for initial in range(1, 16500))
    assert count == 16360
    print(f"{count} initial solo values survive the 12 linked fee and band checks alone.")


def solo_only():
    def simulate(initial):
        receipt = initial
        opening = P * 264_000
        view = View(opening, opening)
        public = []
        actual = []
        for epoch in range(2, 14):
            subsidy = 264_000 if epoch == 2 else 6000
            scan = Scanner()
            row = lane((epoch-1, 0), receipt)
            scan.append([row])
            # No other renewal, registration, burn or extra issuance.
            prefix_view, _ = view.advance(scan.low, scan.high, 100*subsidy, 0,
                                          (P-100)*subsidy)
            view, reduction = prefix_view.advance(0, 0, (P-100)*subsidy, 0, 0, True)
            gross = P*subsidy + receipt
            expired = opening - receipt
            assert expired >= 0 and reduction == max(0, gross-LIMIT)
            opening = gross - reduction
            assert view.minimum <= opening <= view.maximum
            public.append((scan.low, scan.high, row.fee, prefix_view, view, reduction))
            actual.append((opening, receipt))
            receipt = cut(gross, row.net)
        return public, actual
    numbers, exact = simulate(5300)
    other, alternative = simulate(8100)
    assert numbers == other
    assert all(x != y and a != b for (x,a),(y,b) in zip(exact, alternative, strict=True))
    print("Solo alone: 12 periods, identical integer observations, distinct gross and stock each time.")


def thresholds():
    # Deliberately large opening, exact cap and actual unit scale.
    for excess in (0, 1, C - LIMIT):
        gross = LIMIT + excess
        opening = LIMIT
        issue = P * 6000 + 8 * 7 * P
        moved = gross - issue
        assert opening + issue == C and 0 <= moved <= opening
        assert opening + issue == min(gross, LIMIT) + opening - moved + excess
        assert cut(gross, 16_500) == 16_500 * LIMIT // gross
        slots = [16_500, gross - 16_500]
        assert sum(cut(gross, v) for v in slots) <= LIMIT
    assert cut(LIMIT + 1, 16_500) == 16_499
    assert sum(cut(LIMIT + 1, v) for v in (1, LIMIT)) == LIMIT - 1
    # A later floor distinguishes equal previous totals even with all renewals valid.
    split_a, split_b = (40, 140), (90, 90)
    actual = [sum(cut(C, x - 2) for x in pair) for pair in (split_a, split_b)]
    assert sum(split_a) == sum(split_b) and actual == [173, 174]
    print("Exact cut tests at L, L+1 and C. Later floors separate equal totals into 173 and 174.")


def policy():
    # Even without prover issuance the first actual cut can reduce.
    start = P*264000
    first = View(start, start)
    rejects(lambda: first.advance(0, C, start, 0, 0, True))
    below, loss = first.advance(3, 16384, start, 0, 0, True)
    assert below == View(start + 3, start + 16384) and loss == 0
    free, cut_loss = below.advance(0, C, P*6000, 0, 0, True)
    assert free == View(P*6000, start + 16384 + P*6000) and cut_loss == 0
    print(f"Period two blanket exceeds L by {2*start - LIMIT} atoms. "
          "Bounded period two then blanket period three succeeds.")
    # A full retained opening. Ambiguous steps are rejected before consuming
    # room for miners. An exact series can carry a positive reduction.
    due = (P - 1)*6000
    opening = View(LIMIT, LIMIT)
    rejects(lambda: opening.advance(0, C, 6000, 0, due))
    exact, reduced = opening.advance(LIMIT, LIMIT, P*6000, 0, 0, True)
    assert exact == opening and reduced == P*6000
    near = View(LIMIT, LIMIT, LIMIT-6000-10000, LIMIT-6000-10000)
    rejects(lambda: near.advance(3, 16384, 6000, 0, 0, True))
    before, reduction = near.advance(3, 8192, 6000, 0, 0, True)
    assert before.maximum == LIMIT - 1808 and reduction == 0
    # A later period's exact migration cancels the previous opening uncertainty.
    recovered, _ = before.advance(9000, 9000, P*6000, 0, 0, True)
    assert recovered == View(P*6000 + 9000, P*6000 + 9000)
    checks = 0
    for gap in range(-14, 15):
        for lo in range(3, 21):
            for hi in range(lo, 21):
                current = LIMIT - 6000 - gap
                node = View(LIMIT, LIMIT, current, current)
                losses = {max(0, x-gap) for x in range(lo, hi+1)}
                try:
                    state, loss = node.advance(lo, hi, 6000, 0, 0, True)
                except ValueError:
                    assert len(losses) > 1
                else:
                    assert losses == {loss}
                    for x in range(lo, hi+1):
                        assert state.minimum <= min(LIMIT, current+6000+x) <= state.maximum
                checks += 1
    print(f"{checks} near-cut intervals accepted exactly when the reduction is unique.")
    # Stress model. Room after allowing for all remaining scheduled rewards.
    # Uniform feasible solo values 3..16384, no previous uncertainty.
    for room in (4096, 10000, 16384):
        entries = list(range(3, min(room,16384)+1))
        broad = sum(16384 <= room for _ in entries)
        power = sum(1 << (x-1).bit_length() <= room for x in entries)
        clipped = sum(x <= min(room, 16384) for x in entries)
        assert clipped == len(entries)
        print(f"Room {room}: flat {broad}, next power of two {power}, clipped {clipped}, "
              f"exact {len(entries)} out of {len(entries)} values with no haircut.")
    checks = 0
    for lo, hi, x in product(range(1, 21), range(1, 21), range(23)):
        if lo > hi:
            continue
        for base in (0, C-20):
            lower, upper, amount = base+lo, base+hi, base+x
            assert (0 <= amount-lower < C and 0 <= upper-amount < C) == (
                lower <= amount <= upper)
            checks += 1
    print(f"{checks} fixed-width complement checks at both ends of the atom range.")
    # Fixed ceiling vs narrowing the disclosure after each fee.
    fees = [2*i for i in range(12)]
    def pattern(amount):
        return [1 << (amount-fee-1).bit_length() for fee in fees]
    observed = pattern(8195)
    candidates = [i for i in range(25, 16385) if pattern(i) == observed]
    assert candidates == [8195, 8196]
    print(f"Next-power ceilings on 12 linked renewals starting at 8195 leave {candidates}.")


def rollover():
    height = stock = prior = current = releases = cuts = 0
    for _ in range(8 * P + 1):
        height = 3 * P + 1 if height == 7 * P else height + 1
        issue = 264_000 if height <= 2 * P else 6000
        # Last-height import from a mature source, isolated arithmetic.
        moved = 16_500 if prior and height % P == 0 else 0
        prior -= moved
        current += issue + moved
        releases += moved
        stock += issue
        assert prior >= 0 and stock == prior + current <= C
        if height % P == 0:
            assert stock - prior == P * issue + releases
            stock = min(P * issue + releases, LIMIT)
            prior, current, releases = stock, 0, 0
            cuts += 1
    assert cuts == 8 and height == 4 * P + 1
    print(f"{8*P+1} masters, {cuts} seals, one label wrap, final height {height}.")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Enable assertions")
    ordinal_tests()
    check_rejection()
    recurrence()
    solo_only()
    thresholds()
    policy()
    rollover()
