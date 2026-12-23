"""Deterministic wallet reply schedules for a single frozen renewal vector.

All tickets and wallet messages are assumed valid. Times include validation.
None means never. No sampling, mining, keys, or network access.
"""
from dataclasses import dataclass, replace
from decimal import Decimal, localcontext
from enum import Enum
from fractions import Fraction
from itertools import product


class Rule(Enum):
    STRICT = "first ticket only"
    RESIGN = "fresh signature per matching ticket"
    PORTABLE = "cached signature for the frozen vector"


@dataclass(frozen=True)
class Vector:
    strand: int
    period: int
    policy: str
    # Ordered (payment ID, one-use public key) pairs. IDs stand for whole records.
    slots: tuple[tuple[int, int], ...]


@dataclass(frozen=True)
class Ticket:
    vector: Vector
    found: int
    # Earliest time the owner will announce a complete block.
    announce: int | None


@dataclass(frozen=True)
class Request:
    ticket: int
    slot: int
    checked: int
    delivered: int | None
    # Optional reliable public relay of a portable response after delivery.
    relayed: int | None = None


@dataclass(frozen=True)
class Result:
    direct: tuple[int | None, ...]
    ready: tuple[int | None, ...]
    pooled: int | None
    cache_open: int | None
    broadcast: int | None
    public: int | None
    signatures: int


def first(times):
    return min((t for t in times if t is not None), default=None)


def complete(times):
    return None if None in times else max(times)


def run(rule, vector, tickets, requests, deadline):
    """Run one vector. Ticket index breaks simultaneous wallet request ties."""
    n = len(vector.slots)
    assert n > 0 and tickets and 0 <= vector.strand < 8
    assert all(len(set(column)) == n for column in zip(*vector.slots))
    direct = [[None] * n for _ in tickets]
    cache = [None] * n
    pins = {}
    signed = set()
    for event in sorted(requests, key=lambda e: (e.checked, e.ticket)):
        j, i = event.ticket, event.slot
        assert 0 <= j < len(tickets) and 0 <= i < n
        assert tickets[j].found < event.checked
        if tickets[j].vector != vector or event.checked > deadline:
            continue
        # A dropped reply cannot undo the decision. Repeats can resend it.
        if rule == Rule.STRICT and pins.setdefault(i, j) != j:
            continue
        signed.add((i, vector, None if rule == Rule.PORTABLE else j))
        if event.delivered is None:
            assert event.relayed is None
            continue
        assert event.checked < event.delivered
        direct[j][i] = first((direct[j][i], event.delivered))
        if rule == Rule.PORTABLE and event.relayed is not None:
            assert event.delivered < event.relayed
            cache[i] = first((cache[i], event.relayed))

    ready = []
    broadcasts = []
    for ticket, row in zip(tickets, direct):
        shares = complete([first(pair) for pair in zip(row, cache)])
        t = None
        if shares is not None and ticket.vector == vector:
            t = max(ticket.found, shares)
            if ticket.announce is not None and max(t, ticket.announce) <= deadline:
                broadcasts.append(max(t, ticket.announce))
        ready.append(t)
    # Even ticket-specific signatures cannot make the arithmetic private
    # from a coalition holding all same-vector payloads.
    pooled = complete([first(column) for column in zip(*direct)])
    broadcast = first(broadcasts)
    cache_open = complete(cache)
    return Result(tuple(map(complete, direct)), tuple(ready), pooled, cache_open,
                  broadcast, first((cache_open, broadcast)), len(signed))


def fixture(n):
    return Vector(0, 345600, "fixed graph and fee", tuple((i, i + 10000) for i in range(n)))


def examples():
    v = fixture(3)
    a = Ticket(v, 1, None)
    b = Ticket(v, 3, 5)
    requests = [Request(0, i, 2, 4) for i in range(3)]
    requests += [Request(1, i, 5, 6, 7) for i in range(3)]
    strict, resign, portable = [run(r, v, [a, b], requests, 10) for r in Rule]
    assert strict.direct == (4, None) and strict.public is None
    assert resign.direct == (4, 6) and resign.broadcast == 6
    assert portable.cache_open == 7 and portable.broadcast == 6
    assert [s.signatures for s in (strict, resign, portable)] == [3, 6, 3]

    # A lost first reply pins its ticket. A duplicate request for the
    # same ticket can recover exactly the previous authenticated payload.
    lost = [Request(0, 0, 2, None)] + requests[1:]
    strict = run(Rule.STRICT, v, [a, b], lost, 10)
    assert strict.direct == (None, None) and strict.pooled is None
    duplicate = run(Rule.STRICT, v, [a, b], lost + [Request(0, 0, 7, 8)], 10)
    assert duplicate.direct == (8, None) and duplicate.signatures == 3
    assert duplicate.public is None

    # A miner can defer publication after learning the result locally.
    delayed = run(Rule.RESIGN, v, [a, replace(b, announce=9)], requests, 10)
    assert delayed.direct == (4, 6) and delayed.broadcast == delayed.public == 9

    # One direct path per slot succeeds. The solvers can share through
    # the public cache in the portable policy. Both withhold their blocks.
    split = [Request(0, 0, 2, 4, 5), Request(1, 1, 4, 6, 7),
             Request(1, 2, 4, 7, 8), Request(0, 1, 5, None)]
    hidden = [a, replace(b, announce=None)]
    for rule in Rule:
        result = run(rule, v, hidden, split, 10)
        assert result.direct == (None, None) and result.pooled == 7
        assert result.broadcast is None
        if rule == Rule.PORTABLE:
            assert result.ready == (8, 7) and result.public == 8
        else:
            assert result.ready == (None, None) and result.public is None
    silent = [replace(e, relayed=None) for e in split]
    no_cache = run(Rule.PORTABLE, v, hidden, silent, 10)
    assert no_cache.ready == (None, None) and no_cache.public is None
    later = run(Rule.PORTABLE, v, hidden + [Ticket(v, 9, 9)], split, 10)
    assert later.public == 8 and later.ready[2] == later.broadcast == 9

    # An uncommunicated solution makes no reservation. Late payloads
    # still convey information even though settlement has expired.
    late = [Request(1, i, 5, t, t + 1) for i, t in enumerate((6, 7, 11))]
    for rule in Rule:
        result = run(rule, v, [a, b], late, 10)
        assert result.direct == (None, 11) and result.broadcast is None
        assert result.public == (12 if rule == Rule.PORTABLE else None)
        assert run(rule, v, [a, b], late[:2], 10).pooled is None
        assert run(rule, v, [a, b], [Request(0, 0, 11, 12)], 10).signatures == 0

    # Identical keys with changed payment IDs are a different vector.
    altered = [replace(v, slots=v.slots[::-1]), replace(v, strand=1),
               replace(v, period=691200), replace(v, policy="changed"),
               replace(v, slots=((9, 10000),) + v.slots[1:]),
               replace(v, slots=((0, 99999),) + v.slots[1:])]
    for other in altered:
        changed = replace(b, vector=other)
        for rule in Rule:
            result = run(rule, v, [a, changed], requests, 10)
            assert result.ready[1] is None and result.signatures == 3
        with_cache = [replace(x, relayed=5) for x in requests[:3]]
        result = run(Rule.PORTABLE, v, [a, changed], with_cache, 10)
        assert result.public == 5 and result.ready[1] is None


def chances(n, k, m, p):
    """Probability of at least one broadcast under the stated independent model."""
    assert n >= 1 and 1 <= m <= k and 0 <= p <= 1
    return (m * (p / k) ** n,
            1 - (1 - p ** n) ** m,
            (1 - (1 - p) ** m) ** n)


def exhaustive(n, k, m):
    v = fixture(n)
    tickets = [Ticket(v, 0, 0 if j < m else None) for j in range(k)]
    # Per slot enumerate the first request and every direct delivery subset.
    options = list(product(range(k), range(1 << k)))
    broadcasts = [0] * 3
    pools = [0] * 3
    count = 0
    for schedule in product(options, repeat=n):
        events = []
        for i, (first_ticket, subset) in enumerate(schedule):
            for j in range(k):
                arrives = subset & (1 << j)
                events.append(Request(j, i, 1 if first_ticket == j else 2,
                                      3 if arrives else None, 4 if arrives and j < m else None))
        for index, rule in enumerate(Rule):
            outcome = run(rule, v, tickets, events, 5)
            broadcasts[index] += outcome.broadcast is not None
            pools[index] += outcome.pooled is not None
            assert outcome.signatures == (n * k if rule == Rule.RESIGN else n)
        count += 1
    p = Fraction(1, 2)
    assert tuple(Fraction(x, count) for x in broadcasts) == chances(n, k, m, p)
    pooled = (1 - (1 - p) ** k) ** n
    assert tuple(Fraction(x, count) for x in pools) == (p ** n, pooled, pooled)
    return count, *broadcasts, *pools


def main():
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    examples()
    print("n,k,m,schedules,strict,resign,portable,pooled_strict,pooled_resign,pooled_portable")
    for case in [(3, 2, 2), (4, 2, 1), (3, 3, 2), (3, 3, 3)]:
        print(*case, *exhaustive(*case), sep=",")
    print("n,k,m,p,strict,resign,portable")
    with localcontext() as ctx:
        ctx.prec = 50
        p = Decimal("0.99")
        for n in (50, 100, 200, 500, 1000):
            for k, m in [(2, 2), (3, 2), (3, 3)]:
                values = chances(n, k, m, p)
                print(n, k, m, p, *(f"{v:.9E}" for v in values), sep=",")


if __name__ == "__main__":
    main()
