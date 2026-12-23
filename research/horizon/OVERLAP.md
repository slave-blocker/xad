# What the public ring lists imply

The question here is whether the ring lists alone force a particular
output to have been spent. Suppose each valid input uses one real
candidate and no two inputs can spend the same output on this history.
Use only these facts and the candidate lists. Amounts, prior spends,
correlated origins, observations in other blocks and ownership knowledge
can all restrict the possibilities further.

## Two payments

For two labeled payments with rings of 16 sharing t candidates, there
are 256 ordered choices before applying the distinctness rule. Exactly
t use the same output twice. Thus there are 256−t assignments. For
each pair of shared outputs, both orders describe the same spent set.
Counting each such set just once leaves 256−t−C(t,2) possible sets.

| Shared candidates | Assignments to the two payments | Different possible sets of spent outputs |
|---:|---:|---:|
| 0 | 256 | 256 |
| 1 | 255 | 255 |
| 16 | 240 | 120 |

With one shared candidate there are 15 assignments using it in the first
payment, 15 using it in the second and 225 using it in neither. These are
counts. They give no probabilities without an assumption about selection.

## Whole groups

Form a bipartite graph with one vertex per payment on the left and one
per candidate output on the right. Every payment is adjacent to the
candidates in its ring. For a nonempty collection X of payments, let
N(X) be its union of candidates. A possible assignment is a matching
covering every payment. Hall's condition is |N(X)| ≥ |X| for every X.

Define the spare count as the minimum of |N(X)|−|X| over these X. It
is at least k precisely when **every** deletion of up to k candidates
leaves a full assignment. For sufficiency, any deletion reduces each
neighborhood by at most k, preserving Hall's condition. For necessity,
take a collection with smaller spare count and delete enough members
of its neighborhood to leave fewer candidates than payments. When
a full assignment already exists, that uses at most k deletions.

With at least one spare, any particular payment may be assigned any
of its candidates. Remove the chosen payment and output. Every remaining
collection loses at most one candidate and still satisfies Hall. More
generally k spare candidates suffice for any k mutually consistent fixed
assignments. These are feasibility guarantees only.

Sixteen payments with identical rings have no spare. Every candidate
must have been spent. Two identical rings alone have fourteen spare.
Restricting exact repetitions alone can miss a tight collection of
overlapping rings. For example, take three different rings whose three
pairwise intersections are distinct singletons. Fifteen payments on
each give 45 payments and exactly 45 possible outputs. All 45 must be
spent even though no ring occurs sixteen times.

## A layout with a provable margin

The [new experimental variant](overlap.rs) keeps the unrelated
[membership receipts](SEPARATE.md) and changes only the funding layout
and group rule. Each old month has 20 eligible receipts in this fixture.
Four serve as membership receipts. The other 16 are candidate monetary
inputs. Use labels in the field of 16 elements, represented by binary
polynomials of degree below four modulo X⁴+X+1. Label months m and
positions y from 0 to 15. One ring for parameters a,b chooses

    y = a m + b

in each month. The 256 rings contain 16 positions each. Two different
rings with equal slopes are disjoint. With different slopes the equation
for their intersection has exactly one solution, because their slope
difference is invertible. Every candidate lies on 16 rings, one for
each slope. The wallet chooses one locally and uniformly. No other
post is an input to that selection. The finite check compares every
pair of different rings. It counts 1,920 disjoint pairs and 30,720 with
one common position.

A batch has 64 monetary inputs. Limit every exact ring to at most eight
uses. For any collection of payments using r distinct rings, counting
the 16 candidates of each and subtracting at most one per pair gives

    |N(X)| ≥ 16r − C(r,2).

Any over-subtraction due to a candidate in three or more lists only
weakens this lower bound. For r from 1 through 5, subtracting at most
8r payments leaves at least 8, 15, 21, 26 and 30 spare candidates
respectively. For r ≥ 6 take any six rings. They contribute at least
81 candidates for at most 64 payments, leaving at least 17 spare. The
worst-case guarantee is eight, attained by eight repeats of one ring.
The same reasoning allows a cap of 14 if only one spare is required.
A cap of 15 fails by the 45-payment example, which can occur inside
a larger set. Keeping the cap at eight gives a stronger margin.

The collector and public receiver enforce the same cap. If an honest
group generates too many repetitions the candidate fails. There is no
silent redraw or replacement. The cap applies only within this batch.
It gives no guarantee for a union of unrelated batches across time.
The construction still needs every designated membership holder. Its
structured decoy selection would be visible, and the proof gives no
bound on actual signer probabilities given the full published data.

Run `python3 -B research/horizon/check_overlap.py` from the project
root. [Recorded checks](results/overlap.txt) include all two-payment
overlap counts, every pair in the proposed layout, the numerical bounds,
a feasible tight example and 340 smaller systems compared with exhaustive
assignment enumeration.
