"""Finite checks for the stated ideal model. No real wallet data."""
from collections import Counter, defaultdict
from itertools import combinations, product
from math import comb


def tight_ranges():
    # The hidden participants can have different integer bounds.
    cases = 0
    intervals = [(i, j) for j in range(4) for i in range(j + 1)]
    for bounds in product(intervals, repeat=3):
        feasible = defaultdict(list)
        for amounts in product(*(range(a, b + 1) for a, b in bounds)):
            feasible[sum(amounts)].append(amounts)
        for total, amounts in feasible.items():
            low = sum(a for a, b in bounds)
            high = sum(b for a, b in bounds)
            for i, (a, b) in enumerate(bounds):
                lo, hi = max(a, total - high + b), min(b, total - low + a)
                assert {x[i] for x in amounts} == set(range(lo, hi + 1))
                cases += 1
    print("interval projections", cases)


def release_history():
    # Rows are already disclosed exact totals, in the order learned.
    # No counterfactual action can remove a remembered output.
    worlds = list(product(range(3), repeat=5))
    groups = [(0, 1, 2), (0, 1, 2), (0, 1, 2, 3), (2, 3, 4)]
    prior = 0
    for at in range(1, len(groups) + 1):
        possible = defaultdict(set)
        for w in worlds:
            transcript = tuple(sum(w[i] for i in batch) for batch in groups[:at])
            possible[transcript].add(w[3])
        forced = sum(len(v) == 1 for v in possible.values())
        if at <= 2:
            assert forced == 0
        if at == 2:
            assert len(possible) == prior
        if at >= 3:
            assert forced == len(possible)
        prior = len(possible)
        print("outputs,transcripts,forced", at, prior, forced)


def edges(n, radius):
    return [(i, j) for i, j in combinations(range(n), 2)
            if min(j - i, n - j + i) <= radius]


def components(vertices, graph):
    remaining = set(vertices)
    result = []
    while remaining:
        group = {min(remaining)}
        while True:
            new = {i for edge in graph if group.intersection(edge) for i in edge}
            if new.issubset(group):
                break
            group.update(new)
        remaining.difference_update(group)
        result.append(tuple(sorted(group)))
    return result


def pad_histogram(graph, q, values):
    counts = Counter()
    for pads in product(range(q), repeat=len(graph)):
        share = list(values)
        for (u, v), pad in zip(graph, pads):
            share[u] = (share[u] + pad) % q
            share[v] = (share[v] - pad) % q
        counts[tuple(share)] += 1
    return counts


def ideal_pads():
    # Every simple graph on four vertices, including isolated vertices.
    pairs = list(combinations(range(4), 2))
    cases = 0
    for q in [2, 3, 4]:
        for mask in range(1 << len(pairs)):
            graph = [e for i, e in enumerate(pairs) if mask >> i & 1]
            parts = components(range(4), graph)
            # Other inputs just translate this distribution.
            seen = pad_histogram(graph, q, (0,) * 4)
            expected = {v for v in product(range(q), repeat=4)
                        if all(sum(v[i] for i in group) % q == 0 for group in parts)}
            assert set(seen) == expected
            assert set(seen.values()) == {q ** (len(graph) - 4 + len(parts))}
            cases += 1
    print("pad distributions", cases)


def connectivity():
    for radius in (1, 2, 3):
        n = 12
        graph = edges(n, radius)
        for count in range(2 * radius + 1):
            split = 0
            for removed in combinations(range(n), count):
                live = set(range(n)).difference(removed)
                honest = [(i, j) for i, j in graph if i in live and j in live]
                split += len(components(live, honest)) > 1
            assert (split > 0) == (count == 2 * radius)
            print("radius,removed,sets,split", radius, count, comb(n, count), split)


if __name__ == "__main__":
    tight_ranges()
    release_history()
    ideal_pads()
    connectivity()
