"""Reconcile a complete signed directory log with independent size arithmetic."""
import argparse
import csv
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIELDS = ("n,submitted,slaves,body,peak,master,coinbase,total,weight,"
          "post_us,collector_us,open_us,assemble_us,tries,work_us,verify_us").split(",")


def costs(lanes, separate=False, lines=False):
    n = 16 * lanes
    sources_per_month = 20 if lines else (12 if separate else 2 * lanes)
    # One independent choice from 2*lanes eligible receipts per month.
    calendar = ((sources_per_month**16 - 1).bit_length() + 7) // 8
    payment = 2389 - 4 + calendar
    # Imported Schema::pooled(1). One scalar and two vectors of 27 points.
    raw_proof = 32 + 27 * (48 + 96)
    proof = (255 + 27 * (382 + 763) + 7) // 8
    assert (raw_proof, proof) == (3920, 3897)
    credential = 1 + 52 + 52 + 926 if separate else 0
    post = 8 + 2 + 92 + credential + payment + proof
    record = 4 + 32 + credential + payment + proof
    capacity = (65536 - 12) // record
    slaves = (n + capacity - 1) // capacity
    header = 3 + 8 + 8 + 32 + 2 + 4*n + 8 + 4
    summaries = 38 * (slaves + 1) + 52 * n
    ticket = 8 * 32 + 52 + 8 + 3 * 32
    master = header + summaries + ticket + 144 + 52 + 104
    body = 12 * slaves + record * n
    total = body + master + 319
    return dict(n=n, submitted=n * post, slaves=slaves, body=body, peak=12+capacity*record,
                master=master, coinbase=319, total=total, post=post, record=record,
                calendar=calendar, payment=payment, proof=proof, credential=credential,
                pairs=n*(n-1)//2)


def check(log):
    assert re.search(r"test result: ok\. [1-9][0-9]* passed; 0 failed", log)
    case, result = next_result(log)
    lines = case == "LINES"
    separate = case in ("SEPARATE", "LINES")
    values = dict(zip(FIELDS, map(int, result.split(",")), strict=True))
    n = values["n"]
    assert n % 16 == 0 and 64 <= n <= 960
    lanes = n // 16
    if separate:
        assert n == 64
    expected = costs(lanes, separate, lines)
    sources = 10 if lines else (6 if separate else lanes)
    m = 16 * sources
    assert (f"SOURCES,{sources},15,{324060 + sources},{m},{2*m},{7848*m},"
            f"{1650000000000*m},") in log
    for name in expected.keys() & values.keys():
        assert expected[name] == values[name], (name, expected[name], values[name])
    capacity = re.findall(r"CAPACITY,([0-9,]+)", log)
    if capacity:
        entry, = capacity
        count, grew, limit = map(int, entry.split(","))
        assert count == n
    else:
        assert n == 64
        grew, limit = 0, 600000
    assert expected["total"] <= values["weight"] <= limit
    assert (grew == 0) == (values["weight"] <= 600000)
    values.update(prior_heights=grew, limit=limit)
    assert 1 <= values["tries"] <= 512
    assert all(v > 0 for k, v in values.items() if k.endswith("_us"))
    if n == 64 and not separate:
        assert values["submitted"] == 64 * 6390
        assert values["body"] == 64 * 6324 + 7 * 12
    if lines:
        counts, = re.findall(r"OVERLAP,([0-9,]+)", log)
        used, repeat, empty, single, same = map(int, counts.split(","))
        assert 72 <= used <= 256 and 1 <= repeat <= 8
        assert empty + single + same == 64*63//2
        values.update(candidates=used, max_repeat=repeat, disjoint=empty,
                      one_shared=single, identical=same)
    checks = [tuple(map(int, x.split(","))) for x in re.findall(r"VERIFY,([0-9,]+)", log)]
    if checks:
        assert all(m == n and us > 0 for m, workers, us in checks)
        assert checks[0][2] == values["verify_us"]
        assert [x[1] for x in checks] in ([1], [1, 2, 2, 1])
        if len(checks) == 4:
            serial = (checks[0][2] + checks[-1][2])/2
            parallel = (checks[1][2] + checks[2][2])/2
            values.update(single_mean_us=serial, dual_mean_us=parallel,
                          speedup=round(serial / parallel, 5))
    return {"case": case, **expected, **values}


def next_result(log):
    row, = re.findall(r"(DIRECTORY|SEPARATE|LINES),([0-9,]+)", log)
    return row


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("log", nargs="?", type=Path, default=HERE / "results/directory.log")
    parser.add_argument("--model", action="store_true", help="arithmetic only for different widths")
    args = parser.parse_args()
    if args.model:
        rows = [costs(k) for k in (4, 5, 6, 7, 13, 32, 60)]
    else:
        rows = [check(args.log.read_text())]
    out = csv.DictWriter(sys.stdout, list(rows[0]), lineterminator="\n")
    out.writeheader()
    out.writerows(rows)
