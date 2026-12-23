"""Reconcile serialized byte counts with the imported fixture and independent arithmetic."""
import argparse
import csv
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
OLD = HERE.parent / "2026-12-23" / "xad"
SOURCE = OLD / "src/transaction/fail_stop/measurements/slaves/adaptive"
FIELDS = ("fixture,mode,n,payment,proof,payment_slaves,peak,body,coinbase,master,total,"
          "expanded_weight,prior_heights,limit,stamped,shares,attempts,prepare_us,"
          "assemble_us,work_us,verify_ticket_us,release_us").split(",")
SIZES = (50, 100, 200, 500, 1000)


def baseline():
    log, = (OLD / "target").glob("xad-scale.*/benchmark_small_premise.log")
    line, = [line for line in log.read_text().splitlines() if line.startswith("PREMISE,")]
    old = [int(x) for x in line.split(",")[1:]]
    n, height, eligible, width, expanded, signed, proofs, admission, count, _, peak, slaves, seal = old[:13]
    assert (n, height, eligible, width, count, peak, seal) == (50, 669600, 64, 4, 5, 62912, 144)
    assert slaves == signed + proofs + 4*n + count*12
    assert (expanded, signed, proofs, admission) == (316300, 119450, 194850, 316600)
    with (SOURCE / "renew.csv").open() as f:
        entry = next(row for row in csv.DictReader(f)
                     if row["n"] == "1" and row["conversion"] == "same")
    public = sum(int(entry[key]) for key in ("signed", "proof")) + 4
    assert public == int(entry["record"]) == 5420
    # Compare under the same expanded lab master convention as private/replay.rs.
    common = 523 + 16 + 52*n + 38*count + 319
    assert (65536-12)//public == 12
    assert common + public*n + 12*count == 274708
    assert common + 2 + seal + slaves == 318354


def check(row, width):
    n, mode = row["n"], row["mode"]
    assert n in SIZES and mode in [0, 1]
    envelope = 52 + 104 + 104
    payment = 2389 - 4 + width + envelope
    proof = 3897
    length = payment + proof + 4
    capacity = (65536 - 12) // length
    slaves = (n + capacity - 1) // capacity
    header = 3 + 8 + 8 + 32 + 2 + 4*n + 8 + 4
    summaries = 38*(slaves + 1) + 52*n
    ticket = 8*32 + 52 + 8 + 3*32
    master = header + summaries + ticket + 144 + 52 + 104
    body = 12*slaves + n*length
    total = master + body + 319
    sizes = dict(payment=n*payment, proof=n*proof, payment_slaves=slaves,
                 peak=12+capacity*length, body=body, coinbase=319, master=master,
                 total=total,
                 stamped=n*(length-4+10), shares=n*(8+52+32+104))
    # The signed cost outside the fixed-width calendar uses a separate
    # adaptive reference codec. The scale model assumes 6,326 throughout.
    if width == 4 or row["fixture"] == "SCALE":
        sizes["expanded_weight"] = total + n*(6326+envelope-length)
    else:
        assert total <= row["expanded_weight"] <= total + n*200
    for k, expected in sizes.items():
        assert row[k] == expected, (k, row[k], expected)
    assert row["peak"] <= 65536 and row["expanded_weight"] <= row["limit"]
    assert (row["prior_heights"] == 0) == (row["expanded_weight"] <= 600000)
    assert 1 <= row["attempts"] <= 512


def main():
    baseline()
    parser = argparse.ArgumentParser()
    parser.add_argument("log", nargs="?", type=Path, default=HERE / "results/run.log")
    parser.add_argument("--large", action="store_true", help="full signed run with 32 monthly sources")
    parser.add_argument("--portable", action="store_true", help="also require the two-ticket receiver test")
    args = parser.parse_args()
    log = args.log.read_text()
    assert re.search(r"test result: ok\. [1-9][0-9]* passed; 0 failed", log)
    rows = []
    for name, suffix in re.findall(r"(HORIZON|SCALE),([0-9,]+)", log):
        row = dict(zip(FIELDS, [name] + list(map(int, suffix.split(","))), strict=True))
        check(row, 12 if name == "SCALE" or args.large else 4)
        rows.append(row)
    if args.large:
        expected = [("HORIZON", i, n) for i in [0, 1] for n in SIZES]
        assert "SOURCES,32,15,324092,512,1024,4018176,844800000000000," in log
    else:
        expected = [("HORIZON", i, 50) for i in [0, 1]] + [("SCALE", 1, n) for n in SIZES]
    assert sorted((r["fixture"], r["mode"], r["n"]) for r in rows) == sorted(expected)
    if args.portable:
        result, = re.findall(r"PORTABLE,([0-9,]+)", log)
        n, proposal, master_and_slaves, replies, time = map(int, result.split(","))
        assert (n, proposal, master_and_slaves, replies) == (50,331384,331684,9800)
        assert time > 0
    out = csv.DictWriter(sys.stdout, FIELDS, lineterminator="\n")
    out.writeheader()
    out.writerows(sorted(rows, key=lambda x: (x["fixture"], x["n"], x["mode"])))


if __name__ == "__main__":
    main()
