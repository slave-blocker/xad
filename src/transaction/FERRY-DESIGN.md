# One readiness proof, many ferry choices

The wallet wants its seat in as many **distinct live directories** as
possible while releasing as few payment signatures as possible. Ten
miners reporting the same directory give the seat one choice. The
[wallet](../wallet/ferries.rs) tracks those miners separately because
one of them might have all the required passengers.

## What a wallet can measure

For seat A and required companions S, take the current roster list for
A and intersect it with the list for every member of S. Drop rosters
with a redeemed seat. Call the resulting directory hashes E. A pin limits
the collectors queried. It leaves the chain assignments unchanged.

For each visible collector m, let P(m) be the directories with verified
invitations and R(m) those for which it has A's live signed readiness.
The passive `ferry coverage` scan reports, among other counts,

* **Advertised** — the size of the union over m of E ∩ P(m).
* **Carried** — the size of the union over m of E ∩ P(m) ∩ R(m).
* **Ready** — the number of directories in E where a single collector
  has all 63 other seat notices.

Carried / advertised measures how much of the observed opportunity A
has reached. With no advertisements the fraction is undefined. A miner
with the notice and a different miner with the advertisement cannot
jointly satisfy the carried test. A neighbor receipt acknowledges the
proposal, with no claim about individual seat notices.

The wallet can signal all of E with one 205-byte proof per refresh.
For 128 compatible seats the previous three separate notices took 663
bytes per collector. More links still mean more copies. One proof also
links the selected choices and may reveal companion preferences. The
inspector accepts an exact directory hash from `ferry choices`. It
reconstructs that directory locally and rejects stale or ineligible
matches. See the [commands and ranking rules](RENEWALS.md#temporary-ferries).

## Which choices exist

Let v be the number of compatible registrations in one snapshot, b the
number of different rosters, k = 64 the roster size, r the number of
rosters per seat and λ the number per pair. A balanced incomplete block
design (BIBD) satisfies vr = bk and r(k − 1) = λ(v − 1). The first counts
all seat placements. The second counts companions of a fixed seat.
For v > 64 equal coverage of all seats in all b rosters is impossible.
The mean fraction of rosters containing a seat is 64/v. The exact designs
give every seat this fraction, and every pair the same overlap.

| v | b | r | λ | Disjoint primary ferries |
|---:|---:|---:|---:|---:|
| 64 | 1 | 1 | 1 | 1 |
| 65 | 65 | 64 | 63 | 1 |
| 127 | 127 | 64 | 32 | 1 |
| 128 | 254 | 127 | 63 | 2 |
| 256 | 340 | 85 | 21 | 4 |
| 512 | 584 | 73 | 9 | 8 |
| 4,096 | 4,160 | 65 | 1 | 64 |

The first row is the trivial full group. Below 64 no ferry exists.
At 65 omit each seat in turn, starting with the last seat. For 128,
256, 512 and 4,096 use points in a d-dimensional affine space over the
finite field of size q, with (q, d) respectively (2, 7), (4, 4), (8, 3)
and (64, 2). The [constructor](../ledger/ferries/design.rs) labels each
point with its primary group as the low digit and its in-group hash
rank as the other digits. The first partition therefore preserves the
[oldest-first groups](RENEWALS.md#how-wallets-agree-on-a-group).

For each nonzero normal vector a, normalized so its first nonzero digit
is 1, partition by a · x = c for the q field elements c. Each side has
q^(d − 1) = 64 points. Each point occurs once per direction, giving
r = (v − 1)/(q − 1) and b = qr. Two points share a side exactly when
their difference is perpendicular to the normal. There are 63 nonzero
such vectors, giving λ = 63/(q − 1) directions. At 127 remove the last
binary point and keep only the full side of each partition. Each remaining
point differs from the removed point on 64 normals. Two distinct remaining
points give two independent differences from the removed point, so they
both differ from it on 32 normals.

**A required set is stronger than pairwise overlap.** At 128 seats, A
alone has 127 choices. Requiring B leaves 63. Requiring B and C leaves
31. In general, if the differences from A to its companions span t binary
dimensions, exactly 2^(7 − t) − 1 directions remain before redemptions.
The wallet tests actual set containment for every population. Pairwise
overlap alone cannot promise a ferry for an arbitrary set.

### Other populations

Use the oldest-first groups, then put the least-covered seats first with
hash ties derived from the round, category, pass, attempt and seat rank.
Take as many disjoint groups of 64 as fit. Retry a pass containing a
duplicate roster up to eight draws total, skipping it if necessary.
After each accepted pass, counts differ by at most one. If counts start
at h and h + 1, either only seats at h are incremented or every seat at
h is incremented before any seat reaches h + 2.

The experimental limits are 64 passes for 66–126 seats and 16 for
other non-exact sizes above 128, including the primary pass. These
limits bound indexing and verification costs. They do not guarantee
equal pair counts or maximize the number of possible rosters. More
choices cost memory, eligibility checks and potentially more miner work
on active queries. The console queue and each readiness inbox remain
limited to 2,048 seats. The 4,096-seat result tests the matcher alone.

## Comparison with three partitions

The deterministic test uses 128 equally old registrations, a fixed round
ID and the same two primary groups under both policies. For each absence
count it draws 1,024 sets of distinct absent seats using SHAKE256. A
single collector sees every remaining seat and all permit every choice.
The first two result columns count trials with at least one full roster.
The last two count online seats in the union of full rosters, summed
over trials. An output counts at most once per trial.

| Absent | Trials, previous | Trials, balanced | Seats, previous | Seats, balanced |
|---:|---:|---:|---:|---:|
| 0 | 1,024 | 1,024 | 131,072 | 131,072 |
| 1 | 1,024 | 1,024 | 114,239 | 130,048 |
| 2 | 862 | 1,024 | 73,093 | 129,024 |
| 4 | 320 | 1,024 | 21,715 | 122,896 |
| 6 | 82 | 1,024 | 5,341 | 100,160 |
| 8 | 19 | 650 | 1,245 | 44,272 |
| 12 | 0 | 45 | 0 | 2,880 |
| 16 | 0 | 1 | 0 | 64 |

With one to seven absences, the differences from the first absent point
span at most six dimensions. Some nonzero normal is perpendicular to
all of them. Every absent seat lies on one side and the other 64 can
form a ferry. Eight absent points forming an affine basis can block every
choice. The tests check that boundary. These results concern availability
before signing. They give no settlement probability. With even one
absentee at most one of the overlapping alternatives can settle.

Run the comparison from the repository root.

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --release --offline --locked \
  --no-default-features --lib ferry_design_comparison -- --nocapture
```

## Why payment signatures stay specific to one directory

The [payment](renewal.rs) authenticates the directory, ring and commitment
to the masked contribution. The [pairwise masks](renewal/masks.rs) depend
on the directory and all 63 partners. The batch checks the directory on
every append. Copying a signed payment to another miner or repeating the
closing work for a new parent cannot increase its directory count. The
[integration test](renewal/tests.rs) accepts one payment in its chosen
directory and rejects it in the other 126. The current upper bound is
one distinct payment directory per released payment signature.

There is a separate confidentiality constraint on any proposed redesign.
Suppose collectors could learn exact gross totals for every alternative
before settlement, with fixed amounts in common units. Each seat occurs
r times, so summing the totals gives r times the population total T.
Summing just the totals for rosters containing seat i gives
(r − λ) xᵢ + λT, where xᵢ is that seat's amount. In each nontrivial exact
design r > λ, so those totals would uniquely determine every amount.
This is a property of disclosed totals. Readiness discloses none of them.
Any future portable payment proposal must address what overlapping
collectors can learn before confirmation. This experiment keeps the
existing CLSAG authorizations, transaction format and consensus checks.
