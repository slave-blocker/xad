"""Sensitivity of an all-member dependency to independent availability.

This is conditional arithmetic, with no measurements or estimates of real
availability. Include successful validation of the signed response in p.
"""
from decimal import Decimal, localcontext


def report():
    print("n,member_success,all_success,any_missing,min_member_for_99pct_group")
    with localcontext() as ctx:
        ctx.prec = 50
        for n in (50, 100, 200, 500, 1000):
            required = Decimal("0.99") ** (Decimal(1) / n)
            for p in map(Decimal, ("0.99", "0.999", "0.9999")):
                all_ok = p ** n
                assert all_ok <= p and all_ok >= 1 - n * (1 - p)
                print(f"{n},{p},{all_ok:.9f},{1-all_ok:.9f},{required:.9f}")


if __name__ == "__main__":
    report()
