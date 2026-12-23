"""Public sum bounds for the paired receipt fixture, before seeing a proof.

No transaction traces or signer choices are used. The relaxed model permits
any n distinct receipts from m independent pairs of positive integer values.
"""
from fractions import Fraction
from itertools import combinations, product
from math import comb


def interval(m, n, pair, minimum):
    if m < 1 or not 0 <= n <= 2*m or not 0 <= 2*minimum <= pair:
        raise ValueError("invalid paired population")
    singles = min(n, 2*m - n)
    full = (n - singles) // 2
    return (full*pair + singles*minimum,
            full*pair + singles*(pair-minimum))


def multiplicity(m, n, singles):
    # Choose the single pairs, one member from each, then whole pairs.
    if singles < 0 or singles > min(n, 2*m - n) or (n-singles) % 2:
        return 0
    return comb(m, singles) * (1 << singles) * comb(m-singles, (n-singles)//2)


def mean_singles(m, n):
    return Fraction(n*(2*m-n), 2*m-1)


def check_small():
    count = 0
    for m in range(1, 5):
        for pair in range(2, 8):
            for minimum in range(1, pair//2+1):
                options = range(minimum, pair-minimum+1)
                worlds = [tuple(y for x in xs for y in (x, pair-x))
                          for xs in product(options, repeat=m)]
                for n in range(2*m+1):
                    by_singles = [0]*(m+1)
                    possible = set()
                    for chosen in combinations(range(2*m), n):
                        singles = 2*len({i//2 for i in chosen}) - n
                        by_singles[singles] += 1
                        possible.update(sum(row[i] for i in chosen) for row in worlds)
                    lo, hi = interval(m, n, pair, minimum)
                    assert possible == set(range(lo, hi+1))
                    assert all(value == multiplicity(m,n,s) for s,value in enumerate(by_singles))
                    mean = Fraction(sum(s*freq for s,freq in enumerate(by_singles)),comb(2*m,n))
                    assert mean == mean_singles(m,n)
                    count += 1
    return count


def main():
    assert check_small() == 288
    print("pairs,receipts,renewals,full_min,full_max,single_max,single_mean,"
          "gross_min_cents,gross_max_cents,count_cents")
    for m in (32,512):
        for n in sorted({k for k in (50,100,200,500,1000,2*m) if k <= 2*m}):
            ways = [multiplicity(m,n,s) for s in range(m+1)]
            assert sum(ways) == comb(2*m,n)
            mean = mean_singles(m,n)
            assert sum(s*freq for s,freq in enumerate(ways)) == mean*sum(ways)
            lo,hi = interval(m,n,165,1)
            print(f"{m},{2*m},{n},{max(n-m,0)},{n//2},{min(n,2*m-n)},"
                  f"{float(mean):.6f},{lo},{hi},{hi-lo+1}")


if __name__ == "__main__":
    main()
