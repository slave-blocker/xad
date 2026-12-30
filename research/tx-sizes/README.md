# Full-range payment size experiments

The node defaults to [v14](../../src/transaction/WORK.md#version-14-wire-format).
The opt-in `experimental-v15` build uses the same range schedules as the
ternary trial below. Its [selector](../../src/transaction/fail_stop/funding/link/compact/tables.rs)
also reconstructs three header points from two fresh public points
and 257 checked triples. This saves another 238 or 239 signed bytes.
The public tables occupy 26,352 + 74,016 + 63,408 = **163,776 bytes**,
or **97,248 bytes extra** over v14. The software embeds these once.

| Shape | v14 | v15 | Saved |
|---|---:|---:|---:|
| 1 → 1 | 11,224 | 10,414 | 810 |
| 1 → 2 | 16,039 | 14,658 | 1,381 |
| 2 → 1 | 15,287 | 14,477 | 810 |
| 2 → 2 | 20,103 | 18,720 | 1,383 |

The three intermediate experiments below run in separate library test
builds. They keep the same wallet selection, change, fees, 16-member
rings, signature checks and full ordinary credit interval. Each column
reports the entire signed payment in bytes.

| Inputs → outputs | v13 | v14 | New digits | Prepared selector | With ternary digits | Saved vs v13 |
|---|---:|---:|---:|---:|---:|---:|
| 1 → 1 | 11,250 | 11,224 | 10,985 | 10,794 | **10,652** | 598 (5.3%) |
| 1 → 2 | 16,076 | 16,039 | 15,087 | 14,896 | **14,896** | 1,180 (7.3%) |
| 2 → 1 | 15,325 | 15,287 | 15,049 | 14,857 | **14,715** | 610 (4.0%) |
| 2 → 2 | 20,151 | 20,103 | 19,150 | 18,959 | **18,959** | 1,192 (5.9%) |

The columns are cumulative. Preparing the selector saves 191 or 192
bytes over the new digits alone. The final change saves another 142
bytes for each single-output payment. The smallest 2 → 2 fixture
still exceeds the 16 KiB relay band by 2,575 bytes.

The [wallet replay](../../BENCHMARKS.md#same-inputs-and-change) spends
the same receipts and returns the same change in every build. The
[other fixtures](../../BENCHMARKS.md#other-transaction-types) include an
invoice with change and a batch of 64 one-byte bids with no reduction.
The optional detached attachment is separate in every case.

| Fixture | v14 | New digits | Prepared selector | With ternary digits |
|---|---:|---:|---:|---:|
| Invoice with change | 16,071 | 15,119 | 14,928 | 14,928 |
| Swap claim | 7,480 | 7,242 | 7,242 | 7,100 |
| Swap refund | 7,448 | 7,210 | 7,210 | 7,068 |
| 64 renewals | 712,248 | 696,952 | 684,728 | 675,640 |

## New digits

The public output count selects one of two [schedules](schedule.rs).
Both prove each ordinary amount minus one over the exact interval
from zero through 184,467,440,736. No input amount, ring entry,
fee, transaction height or wallet choice selects a schedule.

The [existing proof](../../src/transaction/fail_stop/funding/compact/digits.rs)
represents a digit by selecting half a list of roots. Subtract the
smallest possible sum from the selected sum to obtain the digit.
All possible sums must stay inside the intended interval and every
digit must occur. The complementary roots give the other factor.
The verifier still checks every coefficient of their product.

* **One output** uses eight base-20 digits, then a base-six digit
  and a final bit of weight 30,867,440,737. The first eight cover
  25,600,000,000 values. The base-six position extends the count to
  153,600,000,000. The final bit reaches the strand ceiling exactly.
  The same code handles swap and conversion bounds.
* **Two outputs** each use three base-656 digits and a base-655 digit.
  The third weight is 656² − 49. This leaves 282,268,321 values
  before the last position. Its weight is 281,628,704. Multiplying
  that by 654 and adding the preceding count gives 184,467,440,737.
  The prover uses 16-bit indices internally and still scans all entries.

Each next weight is positive and at most the number of values already
covered. Consecutive shifted intervals therefore touch or overlap.
The [tests](schedule.rs) enumerate the subsets, check every digit's
polynomial product and verify the interval endpoints.

## Why use different schedules

A coefficient pair costs 48 bytes in G1 and 96 in G2. Each output
also has a 96-byte link. The largest factor degree determines the
number of shared powers. More expensive shared powers pay off when
two outputs can share them.

| Schedule | Shared bytes | Pairs per output | Bytes per output with link | Raw range bytes |
|---|---:|---:|---:|---:|
| v14, one output | 480 | 30 | 4,416 | 4,896 |
| Trial, one output | 672 | 27 | 3,984 | 4,656 |
| v14, two outputs | 480 | 30 | 4,416 | 9,312 |
| Trial, two outputs | 1,248 | 24 | 3,552 | 8,352 |

The new digits alone keep the selector at 3,888 or 6,768 raw bytes.
All experiments use [v14 prefix packing](../../src/transaction/fail_stop/funding/compact/packed.rs).
For example, the 1 → 2 proof has 12,240 raw bytes. Packing removes
78 bytes and the rest of the transaction adds 2,925, giving 15,087.

## Prepared selector

The [test setup](prepared.rs) moves two G2 bases into a public table.
It includes 32 G1 points, one per position across two rings. The total
table costs 1,728 bytes. Each import checks the two bases and all 32
points before use. Ten payments recover the table's byte cost compared
with the same digit schedule and a fresh pair of bases each time.

For G1 generator G, G2 generator P, bases H and K and positions z from
1 through 32, the importer checks each point D separately.

```text
e(D[z], H + zK) = e(G, P)
```

These H and K refer only to the selector's BLS12-381 bases. The
Curve41417 amount generator is separate. The prover computes each
slot correction from its public D and fresh local values. The verifier
restores H and K from the table before the usual header and per-slot
checks. The payment still has fresh projection values, witnesses and
masks. Tests exercise every position in both rings, including the
implicit final slot, and reject modifications to the table.

The raw selector now costs 3,696 or 6,576 bytes. The table changes
which values are shared across payments. Its privacy implications
need independent review.

## Balanced ternary for one output

The [ternary schedule](../../src/transaction/fail_stop/funding/compact/digits/single.rs) uses seven base-27 digits, a base-9
digit and a bit. The first eight positions give 3²³ = 94,143,178,827
values. The final bit adds 90,324,261,910 to reach exactly
184,467,440,737 values, including zero. For ordinary payments the
proved number is the credit minus one.

The centered roots for a base-27 digit are 0 and the opposite pairs
±1, ±3 and ±9. Every balanced ternary sum is a choice of four roots.
Select the indicated sign for each nonzero trit, then complete the
selection with zero and unused opposite pairs as needed. All
four-root sums are in −13 through 13. The base-9 digit uses 0, ±1
and ±3 with three selected roots. The tests enumerate every subset
and multiply both factors back together for every digit.

A base-27 digit sends four G1 and three G2 coefficients. The complementary
degrees enter the setup checks, the shift applied to the first
coefficient and every product equation. Symmetry makes all odd elementary
coefficients of the public root set zero. Only powers 2, 3, 4, 6, 8, 10,
12 and 14 travel in G1. Keeping power 3 preserves the two checks of
power 4 through the multiplier and its square. Every later even power
is checked against the previous even power. Two G2 multipliers take
192 bytes, so the shared part costs 576 bytes.

| Component | Raw bytes |
|---|---:|
| Shared powers and multipliers | 576 |
| Seven base-27 digits | 3,360 |
| Base-9 digit | 336 |
| Final bit | 144 |
| Amount link | 96 |
| **Single-output range** | **4,512** |

With the prepared selector, the 1 → 1 proof takes 8,208 raw bytes
and 8,156 packed bytes. The rest of the payment takes 2,496 bytes.
Two outputs continue to use the 8,352-byte two-column proof.

## What the size bound covers

[The byte budget check](budget.py) gives a lower bound for this specific
equal-degree range encoding before packing. It assumes gapless integer digits,
separate coefficient pairs for each output, one link per output and
the current shared-power layout. Other proof designs can have different
costs.

For degree k, at most C(2k, k) subsets can produce distinct digits.
The check tightens this count at degrees 4, 5 and 7 by enumerating the
possible integer roots from the middle out. The two middle roots must
differ by one to reach the second digit, since duplicates already put
the count below the thresholds being tested. If an extension costs more
than the first missing digit, all subsequent changes would skip that
digit too. The search also bounds the remaining number of distinct sums
by counting each possible choice of the still unassigned roots separately.

For each maximum degree, the check tries every mix of digit degrees
using dynamic programming. A column must distinguish at least
184,467,440,737 values. Even allowing every combination of digits to be
distinct, the cheapest range sizes are 4,656 and 8,352 bytes. The first trial
attains both. The ternary experiment changes the degrees and which
powers are sent, so the single-output lower bound does not apply to it.

For the ternary layout the check separately counts groups of up to
r ternary digits, called trits, and any number of individual bits.
A group of k trits costs k + 1 G1 and k G2 points. The total digits
must give at least as many combinations as the strand capacity. The
check tries every group limit and counts the shared powers and links.
The best possible raw range sizes within this layout are 4,512 and
8,352 bytes. This explains why the final experiment changes only the
single-output schedule.

For 2 → 2, hold the two-column range and the other 4,126 signed bytes
fixed. Even allowing all proof prefixes to share one integer and half
the fields to omit flags, the 16 KiB band permits **at most 3,984 raw
bytes** for the selector.
The [current selector](../../src/transaction/fail_stop/funding/link/compact.rs)
uses 6,768. Just the 15 G2 weights and 16 G1 corrections in each of two
16-member rings use 4,416 bytes. Even removing the whole shared header
and all other selector fields from the size calculation would miss the
band. Reaching it would require a change to the per-member evidence
or another part of the proof.

## Reproduce

The budget check needs only Python 3. The replays use the
[normal dependencies](../../README.md#build-and-run) with locked Cargo
packages available locally. Run each command separately from the
repository root. The default replay runs focused tests. The full replay
includes the wallet-to-block and ferry tests.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
python3 research/tx-sizes/budget.py
python3 research/tx-sizes/run.py
python3 research/tx-sizes/run.py --prepared
python3 research/tx-sizes/run.py --ternary
python3 research/tx-sizes/run.py --ternary --full
```

Add `--full` to any replay for the release library suite. The
[runner](run.py) creates a private source copy under `target/`,
applies the selected changes and adjusts the expected sizes in the
copied tests. Versions 252, 251 and 250 identify the three experiments.
The copied crate rejects normal builds. Its [test setup](trial.rs)
generates and imports these public parameter tables in memory on first use.

| Build | One output | Two outputs | Selector | Total bytes |
|---|---:|---:|---:|---:|
| v14, one shared file | — | — | — | 66,528 |
| New digits | 29,520 | 74,016 | 0 | 103,536 |
| Prepared selector | 29,520 | 74,016 | 1,728 | 105,264 |
| With ternary digits | 26,352 | 74,016 | 1,728 | 102,096 |

The intermediate ternary trial needs 35,568 more bytes of serialized public
parameters than v14, about 34.7 KiB. This measures the encoded tables.
Memory use after loading them is a separate cost. A network using
these parameters would need one common set for all payments. The
tables contain no wallet data and never travel inside a transaction.
The existing `radix.bin` stays untouched.

Counting one copy of the tables and one copy of each payment, the
extra storage is recovered after 63 single-output payments at 572
bytes saved each, or 32 two-output payments at 1,143–1,144 bytes
saved each. Every comparison here uses v14 as the baseline.

## Computation cost

The [wallet-to-block test](../../src/node/payment_tests.rs) also
measured the following times in milliseconds. These are individual
samples from the two-worker release suites with parameters already
loaded. The two-output experiment saves bytes but took longer to
validate in this run.

| Inputs → outputs | v14 create | Trial create | v14 validate | Trial validate |
|---|---:|---:|---:|---:|
| 1 → 1 | 632 | 626 | 496 | 484 |
| 1 → 2 | 1,097 | 1,146 | 735 | 854 |
| 2 → 1 | 769 | 758 | 675 | 664 |
| 2 → 2 | 1,265 | 1,343 | 946 | 1,071 |

## Review status

The tests measure sizes and check functional correctness. They provide
no proof of joint confidentiality for the changed powers, selector and
serials. The three intermediate experiments use ephemeral tables. The v15
build embeds fixed public parameters generated locally for testing.
It has no network activation rule or independently audited setup. Independent review of privacy, soundness and
setup is needed before any consensus use.
