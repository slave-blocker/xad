"""Count v14 normalized funding fields. No signing or cryptography."""
from math import prod

CAPACITY = 184_467_440_737
G1 = [55]
G2 = [55, 27]


def digits(maximum, columns=1):
    # compact/digits/classic.rs plan, then compact/digits.rs layout
    n = maximum + 1
    size, places = 1, []
    while size <= n // 6:
        places.append(4)
        size *= 6
    remainder = n - size
    if size < remainder <= 4 * size and remainder % 4 == 0:
        places.append(4)
        size += remainder
    else:
        while size < n:
            places.append(2)
            size += min(size, n-size)
    assert size == n and len(places) <= 22
    column = []
    for roots in places:
        column += (roots // 2)*G1 + (roots // 2)*G2
    return 2*G2 + 6*G1 + columns*(column + G2)


def packed(radices):
    # compact/packed.rs groups 19 leading digits in one mixed-radix word.
    total = 47 * len(radices)
    for i in range(0, len(radices), 19):
        total += ((prod(radices[i:i+19])-1).bit_length()+7)//8
    return total


if __name__ == "__main__":
    selector = 7*G1 + 8*G2 + 15*(G2+G1) + G1 + 4*G2 + 4*G1
    base = digits(CAPACITY-1)
    pair = digits(CAPACITY-1, 2)
    assert (48*len(base), 48*len(pair)) == (4896, 9312)
    original = packed(selector + base)
    dual = packed(selector + pair)
    print(f"v14 single selector and credit {original} bytes, dual {dual}, delta {dual-original}.")
    for ceiling in (4096, 10000, 16384, 32768, CAPACITY):
        short = digits(ceiling-3)
        print(f"Ceiling {ceiling}, fee 2: extra shifted proof {packed(short)}, "
              f"replacement delta {packed(selector+short)-original} packed bytes.")
