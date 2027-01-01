"""Independent integer tests. Synthetic catalogs only. No transactions or keys."""
from itertools import combinations, product

N = 345_600
C = 184_467_440_737
MAX = 56 * N
L = C - 6000 * N - MAX


def convert(gross, value):
    return value if gross <= L else value * L // gross


def splits(net, gross):
    return [(convert(gross, x), convert(gross, net-x)) for x in range(1, net)]


def peaks(pairs, fee):
    u = max(x for x, _ in pairs if x > fee)
    v = max(x+y for x, y in pairs if min(x, y) > fee)
    return u, v


def best(groups, k, u, v):
    return k*u if k <= groups else (2*groups-k)*u + (k-groups)*v


def exhaustive():
    """Enumerate positive ordinary splits and actual subsets of eligible slots."""
    checked = 0
    for net, gross in product(range(7, 12), [0, L+1, C]):
        pairs = splits(net, gross)
        if not any(min(row) > 2 for row in pairs):
            continue
        u, v = peaks(pairs, 2)
        brute = [0]*7
        for catalog in product(pairs, repeat=3):
            eligible = [x for row in catalog for x in row if x > 2]
            for k in range(len(eligible)+1):
                for selected in combinations(eligible, k):
                    brute[k] = max(brute[k], sum(selected))
                    checked += 1
        assert brute == [best(3, k, u, v) for k in range(7)]
    print(f"Small catalogs: {checked} eligible subsets with multiplicity, all peaks matched")


def full_ring(net, gross):
    """Enumerate all subsets of 16 distinct positions, maximize per touched group."""
    pairs = splits(net, gross)
    u, v = peaks(pairs, 2)
    costs = [0, u, u, v]
    expected = [best(8, k, u, v) for k in range(17)]
    maxima = [0]*17
    for mask in range(1 << 16):
        k = mask.bit_count()
        value = sum(costs[(mask >> i) & 3] for i in range(0, 16, 2))
        maxima[k] = max(maxima[k], value)
    assert maxima == expected
    # Cheapest irrevocable public reservation with a minimum 3 per solo.
    charged = 0
    for k in range(1, 17):
        charged = max(maxima[k], charged+3)
        assert charged == min(k, 8)*u + max(k-8, 0)*max(3, v-u)
        if k == 15:
            print(f"S={net}, prior reduction={max(gross-L, 0)}, k=15: "
                  f"ring sum {15*convert(gross, net)}, shared {maxima[k]}, sequential {charged}")
    return maxima


def tail():
    # Earlier transfers leave only eight positive sibling pairs in the old budget.
    # Test each possible sum on each subsequent prefix. No selected identity is sent.
    room = 8*374
    assert 15*374 > room
    old_issued = N*6000
    prior_moved = old_issued - room
    for k in range(1, 17):
        maximum = best(8, k, 373, 374)
        minimum = best(8, k, 3, 374)
        assert maximum <= room
        assert 2*old_issued + 15*374 < L
        assert minimum >= 3*k
        for d in range(minimum, maximum+1):
            # One possible cumulative debit. Each is compatible with a
            # spread-out pattern of doubles and singles at this prefix.
            old = room-d
            current = prior_moved + d + old_issued
            assert old >= 0 and old+current == 2*old_issued
            assert current <= L
    assert best(8, 15, 373, 374) == 2991
    assert 8*373 + 7*3 == 3005
    print(f"Tail stock {2*old_issued}, retained limit {L}, old room {room}: 16 prefixes fit")
    # Same effect without using nearly all opening stock.
    net = 150_000_000
    assert 8*net < old_issued < 15*net
    assert best(8, 15, net-1, net) == 1_199_999_999
    assert 2*old_issued < L
    print("Synthetic 8 large pairs: even with full 2073600000 old room, the ring sum fails")


def mixed():
    observations = set()
    closing = set()
    prices = set()
    reductions = set()
    for x in range(3, 16499):
        gross = N*264000 + 5_523_398*16500 + x + 16500
        assert gross == L-3637+x
        kept, loss = min(gross, L), max(0, gross-L)
        assert kept + loss == gross
        price = convert(gross, 16498)
        assert price == (16498 if x <= 3637 else 16497)
        observations.add((kept, loss))
        closing.add(kept)
        reductions.add(loss)
        prices.add(price)
        if x < 3637:
            paid = MAX + 3637-x-3657
            assert 20 <= paid <= MAX
            assert kept+1+N*6000+paid <= C
            assert kept+N*6000+paid+3657 == C
    assert (len(closing), len(reductions), len(prices), len(observations)) == (3635, 12862, 2, 16496)
    print("Cut classes: closing=3635, reduction=12862, price=2, joint=16496")


def claims():
    cases = 0
    for net in range(2, 11):
        for mask in range(1, 1 << (net-1)):
            values = [i+1 for i in range(net-1) if mask & (1 << i)]
            worst = max(x+net-y for x in values for y in values)
            assert worst-net == max(values)-min(values)
            cases += 1
    print(f"Independent claim sets: {cases} exact slack bounds")


if __name__ == "__main__":
    claims()
    exhaustive()
    for amount in [374, 16499]:
        for before in [L, L+1, C]:
            full_ring(amount, before)
    tail()
    mixed()
