"""Exact passive connectivity arithmetic for synthetic, unbiased rosters."""
from fractions import Fraction
from itertools import combinations
from math import comb

from check_privacy import components, edges


def connected(n, c, r):
    # Condition on an honest origin. Read lengths of the gaps consumed
    # by c removed positions after each of h surviving vertices.
    h = n - c
    assert 2 <= h <= n and 1 <= r and 2*r < n
    total = comb(n - 1, h - 1)
    good = total
    for k in range(2, min(h, c // r) + 1):
        count = comb(h, k) * comb(n - 1 - r*k, h - 1)
        good += (-1)**k * (1-k) * count
    assert 0 <= good <= total
    return Fraction(good, total)


def separated(n, c, s, r=1):
    # Probability that a particular set of s remaining slots and its
    # complement have no direct adjacency in one random radius-r cycle.
    h = n - c
    assert 1 <= s < h and 2*r < n
    ways = 0
    for b in range(1, min(s, h-s, c//(2*r))+1):
        runs, rem = divmod(h*comb(s-1, b-1)*comb(h-s-1, b-1), b)
        assert not rem
        ways += runs * comb(n-1-2*b*r, h-1)
    return Fraction(ways, comb(h,s)*comb(n-1,h-1))


def union_terms(n, c):
    h = n-c
    for s in range(1, h//2+1):
        multiplicity = comb(h,s)
        if 2*s == h:
            multiplicity //= 2
        yield multiplicity, separated(n,c,s)


def failure_bound(terms, layers):
    # Rational arithmetic. Stop early at 1 for an uninformative bound.
    total = Fraction()
    for count, probability in terms:
        total += count * probability**layers
        if total >= 1:
            return Fraction(1)
    return total


def enumerate_small():
    count = 0
    for n in range(3, 10):
        for r in range(1, (n-1)//2+1):
            graph = edges(n,r)
            for c in range(n-1):
                h = n-c
                cases = comb(n,c)
                success = 0
                cuts = [0]*h
                for deleted in combinations(range(n), c):
                    live = set(range(n)).difference(deleted)
                    rem = [(i,j) for i,j in graph if i in live and j in live]
                    success += len(components(live,rem)) == 1
                    for s in range(1,h):
                        for left in combinations(live,s):
                            if all((i in left) == (j in left) for i,j in rem):
                                cuts[s] += 1
                assert connected(n,c,r) == Fraction(success,cases)
                for s in range(1,h):
                    assert separated(n,c,s,r) == Fraction(cuts[s],cases*comb(h,s))
                    count += 1
                if r == 1:
                    assert 1-connected(n,c,r) <= failure_bound(list(union_terms(n,c)), 1)
    return count


def main():
    assert enumerate_small() > 0
    target = Fraction(1,10000)
    print("n,removed,cycle2_split,cycles2_upper,min_radius,min_layers_for_bound,layers_upper")
    for n in (50,100,200,500,1000):
        for c in (n//10,n//4,n//3):
            terms = list(union_terms(n,c))
            radius = next(r for r in range(1,(n+1)//2) if 1-connected(n,c,r)<=target)
            d = 1
            while failure_bound(terms,d)>target:
                d += 1
            print(f"{n},{c},{float(1-connected(n,c,2)):.8g},"
                  f"{float(failure_bound(terms,2)):.8g},{radius},{d},"
                  f"{float(failure_bound(terms,d)):.8g}")


if __name__ == "__main__":
    main()
