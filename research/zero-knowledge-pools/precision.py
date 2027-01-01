"""Check the cost of coarse public answers without any wallet secrets."""

from itertools import product

from check import C, L, convert, peaks, splits


def partitions(size):
    """Enumerate unlabeled partitions of consecutive counts, in increasing order."""
    groups = []

    def step(n):
        if n == size:
            yield tuple(tuple(group) for group in groups)
            return
        for group in groups:
            group.append(n)
            yield from step(n+1)
            group.pop()
        groups.append([n])
        yield from step(n+1)
        groups.pop()

    yield from step(0)


def optimum(counts, labels):
    q, r = divmod(counts, labels)
    return labels*q*(q-1)//2 + r*q


def verify_partitions():
    tested = 0
    for n in range(1, 10):
        minima = {}
        for cells in partitions(n):
            labels = len(cells)
            lost = sum(k-row[0] for row in cells for k in row)
            minima[labels] = min(lost, minima.get(labels, lost))
            tested += 1
        assert minima == {t: optimum(n, t) for t in range(1, n+1)}
    print(f"Precision optimum matched all {tested} partitions up to nine counts")


def quote(room, gross, labels, minimum=3):
    """Balance classes by number of feasible second-payment sizes."""
    assert minimum <= gross <= room and 0 < labels
    choices = max(0, room-gross-minimum+1)
    n = max(1, room-2*minimum+2)
    labels = min(labels, n)
    q, r = divmod(n, labels)
    pivot = (labels-r)*q
    if choices < pivot:
        base = choices//q*q
    else:
        base = pivot + (choices-pivot)//(q+1)*(q+1)
    return room if base == 0 else room-minimum+1-base


def pressure(room=300):
    feasible = [(x, y) for x in range(3, room+1) for y in range(3, room+1) if x+y <= room]
    n = room-4
    for t in [1, 2, 4, 8, 16, 37, 74, 148, n]:
        offered = {x: quote(room, x, t) for x in range(3, room+1)}
        assert all(x <= upper <= room for x, upper in offered.items())
        assert len(set(offered.values())) == t
        denied = sum(1 for x, y in feasible if offered[x]+y > room)
        assert denied == optimum(n, t)
        print(f"Room {room}, {t:3} labels, denied {denied:5} of {len(feasible)} feasible ordered pairs")
    assert quote(300, 250, 1) == 300
    assert quote(300, 250, 16) == 262


def heterogeneous():
    """Compare the marginal limit with an oracle for a mixed catalog.
    Each visible candidate pair can have zero, one or two of its slots
    represented. Pick any k distinct visible slots and allow every
    fee-compatible split independently. Ring incidence is relaxed here.
    """
    exact = strict_gain = count = 0
    for totals, prior in product([(9, 21, 33, 54), (12, 100, 177, 374)], [L, L+1, C]):
        prices = [convert(prior, s) for s in totals]
        maxima = [peaks(splits(s, prior), 2) for s in totals]
        for seen in product(range(3), repeat=len(totals)):
            top = []
            for s, price, slots in zip(totals, prices, seen):
                one = convert(prior, s-1)
                top.extend([one, min(price, 2*one)-one][:slots])
            if not top:
                continue
            top.sort(reverse=True)
            oracle = [0]*(len(top)+1)
            for pick in product(*(range(s+1) for s in seen)):
                peak = sum((0, u, v)[k] for k, (u, v) in zip(pick, maxima))
                oracle[sum(pick)] = max(oracle[sum(pick)], peak)
            for k in range(1, len(top)+1):
                old = k*max(price for price, slots in zip(prices, seen) if slots)
                limit = sum(top[:k])
                assert oracle[k] <= limit <= old
                count += 1
                exact += oracle[k] == limit
                strict_gain += limit < old
    print(f"Mixed groups {count} budgets, {strict_gain} tighter than independent maxima, {exact} exact")


if __name__ == "__main__":
    verify_partitions()
    pressure()
    heterogeneous()
