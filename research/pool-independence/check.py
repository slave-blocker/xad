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
                        assert gross == now + moved + reward - (fee + toll)
                        expired = old - moved
                        public_cut = max(0, gross - limit)
                        kept = min(gross, limit)
                        assert kept + public_cut + fee + toll - reward - now == moved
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


def decode(closed, recent, limit):
    """Fresh scan of the two event lists, with no stock argument."""
    def gross(rows):
        return sum(i + m - o for i, m, o in rows)

    return min(gross(closed), limit) - sum(m for _, m, _ in recent), gross(recent)


def check_pruned():
    """Small periods allow a fresh scan after every payment and pruning."""
    limit = 100
    prior = current = 0
    # Each history is a pair of lists. No balances or scales are retained.
    issuance = ([], [])
    payouts = ([], [])
    for height in range(1, 101):
        issue = 12 + (20 if height % 9 == 0 else 0)
        moved = min(prior, 10 + height % 13)
        fee = min(current, 22)
        burn = min(fee, 20 if height % 4 == 0 else 2)
        reward = issue + fee - burn
        issuance[1].append((issue, moved, burn))
        payouts[1].append((reward, moved, fee))
        prior -= moved
        current += issue + moved - burn
        for rows in (issuance, payouts):
            assert decode(*rows, limit) == (prior, current)
        if height % 10 == 0:
            kept = min(current, limit)
            reduction = current - kept
            for _, recent in (issuance, payouts):
                net = sum(i - o for i, _, o in recent)
                assert kept + reduction - net == sum(m for _, m, _ in recent)
            prior, current = kept, 0
            issuance, payouts = (issuance[1], []), (payouts[1], [])
            assert decode(*issuance, limit) == decode(*payouts, limit) == (prior, 0)
    print("Both event projections matched fresh scans across 100 steps and 10 toy seals.")


def check_windows():
    """Stress public arithmetic through rollover, using synthetic entitlements."""
    tip = prior = current = 0
    opening = deposits = burns = migrations = 0
    rewards = charges = 0
    authorized = destroyed = cuts = reduced = 0
    for index in range(1, 8 * PERIOD + 2):
        height = 3 * PERIOD + 1 if tip == 7 * PERIOD else tip + 1
        block = 264_000 if height <= 2 * PERIOD else 6_000
        # The award policy reads reconstructed stock, never serialized balances.
        stock = opening + deposits - burns
        free = CAP - reserve(tip) - stock
        award = min(MAX_AWARD, free) if free >= 20 else 0
        assert 0 <= award <= free
        assert opening + rewards + reserve(tip) + award <= CAP + charges
        assert opening + rewards + reserve(tip) + free + 1 > CAP + charges
        issue = block + award
        seal = height % PERIOD == 0
        # Alternate large renewals with expiry. These are aggregate events only.
        moved = prior if seal and (index // PERIOD) % 3 else 0
        burn = int(height > PERIOD and height % PERIOD == 123)
        fees = burn + int(moved > 0) + min(16, current - burn)
        assert burn <= current and burn <= fees <= current + moved

        # Forward balances versus sums of retained deltas.
        prior -= moved
        current += moved + issue - burn
        deposits += issue
        migrations += moved
        burns += burn
        rewards += issue + fees - burn
        charges += fees
        authorized += issue
        destroyed += burn
        assert prior == opening - migrations >= 0
        assert current == deposits + migrations - burns
        assert current == rewards + migrations - charges
        assert prior + current <= CAP
        if seal:
            cuts += 1
            reduced += current > LIMIT
            reduction = max(0, current - LIMIT)
            destroyed += prior + reduction
            prior, current = min(current, LIMIT), 0
            assert prior + reduction + burns - deposits == migrations
            assert prior + reduction + charges - rewards == migrations
            opening = min(deposits + migrations - burns, LIMIT)
            deposits = migrations = burns = 0
            rewards = charges = 0
        assert prior + current == opening + deposits - burns == authorized - destroyed
        observed = rewards + migrations - charges
        assert (authorized - destroyed - observed, observed) == (prior, current)
        assert prior + current + reserve(height) <= CAP
        tip = height
    assert cuts == 8 and reduced > 0 and tip == 4 * PERIOD + 1
    print(f"{index:,} steps through height rollover, {cuts} seals, {reduced} reductions.")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    check_small()
    check_pruned()
    check_windows()
