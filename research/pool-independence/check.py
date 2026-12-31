"""Independent integer tests of the monetary abstraction. No proof generation."""

from itertools import product

PERIOD = 345_600
CAP = 184_467_440_737
MAX_AWARD = 56 * PERIOD
LIMIT = CAP - 6_000 * PERIOD - MAX_AWARD


def check_small():
    """Enumerate one current spend and one migration, including omissions."""
    checked = rounded = 0
    limit = 7
    for old, now in product(range(7), repeat=2):
        for debit, moved in product(range(now + 1), range(old + 1)):
            for fee, toll in product(range(debit + 1), range(moved + 1)):
                for burn in range(fee + 1):
                    for grant in (0, 3):
                        issued = 2 + grant
                        reward = issued + fee + toll - burn
                        credits = [now - debit, debit - fee, moved - toll, reward]
                        gross = now + moved + issued - burn
                        assert sum(credits) == gross
                        expired = old - moved
                        public_cut = max(0, gross - limit)
                        live = sum(x * min(gross, limit) // gross for x in credits)
                        gap = min(gross, limit) - live
                        assert 0 <= gap < len(credits)
                        assert old + now + issued == live + burn + expired + public_cut + gap
                        rounded += gap > 0
                        checked += 1
    assert rounded > 0
    print(f"{checked:,} small debit and fee cases, {rounded:,} with rounding residue.")


def reserve(tip):
    if tip < 2 * PERIOD:
        return (2 * PERIOD - tip) * 264_000
    return (PERIOD - tip % PERIOD) * 6_000


def check_windows():
    """Stress public arithmetic through rollover, using synthetic entitlements."""
    tip = prior = current = 0
    opening = deposits = burns = migrations = 0
    authorized = destroyed = cuts = reduced = 0
    for index in range(1, 8 * PERIOD + 2):
        height = 3 * PERIOD + 1 if tip == 7 * PERIOD else tip + 1
        block = 264_000 if height <= 2 * PERIOD else 6_000
        # The award policy reads reconstructed stock, never serialized balances.
        stock = opening + deposits - burns
        free = CAP - reserve(tip) - stock
        award = min(MAX_AWARD, free) if free >= 20 else 0
        assert 0 <= award <= free
        issue = block + award
        seal = height % PERIOD == 0
        # Alternate large renewals with expiry. These are aggregate events only.
        moved = prior if seal and (index // PERIOD) % 3 else 0
        burn = int(height > PERIOD and height % PERIOD == 123)
        fees = burn + int(moved > 0)
        assert burn <= current and burn <= fees <= current + moved

        # Forward balances versus sums of retained deltas.
        prior -= moved
        current += moved + issue - burn
        deposits += issue
        migrations += moved
        burns += burn
        authorized += issue
        destroyed += burn
        assert prior == opening - migrations >= 0
        assert current == deposits + migrations - burns
        assert prior + current <= CAP
        if seal:
            cuts += 1
            reduced += current > LIMIT
            destroyed += prior + max(0, current - LIMIT)
            prior, current = min(current, LIMIT), 0
            opening = min(deposits + migrations - burns, LIMIT)
            deposits = migrations = burns = 0
        assert prior + current == opening + deposits - burns == authorized - destroyed
        assert prior + current + reserve(height) <= CAP
        tip = height
    assert cuts == 8 and reduced > 0 and tip == 4 * PERIOD + 1
    print(f"{index:,} steps through height rollover, {cuts} seals, {reduced} reductions.")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    check_small()
    check_windows()
