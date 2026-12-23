# Which group totals do the masks expose?

The [ideal pad theorem](PRIVACY.md) gives one opening triple per
connected group of remaining honest slots. A design error would be to
interpret a large batch as one large group without checking this
condition. The current Rust experiment places each slot next to its
two nearest neighbors in each direction on one cycle. Four well-placed
passive participants can separate it. This note quantifies a different
question about uniformly random order, using only combinatorics.

## One cyclic order

Fix a passive set of c slots **before** drawing a uniform permutation
of n slots. Assume h = n−c ≥ 2 honest slots. Distinguish one honest
slot, start there and count removed positions after each successive
honest slot. Each vector of h nonnegative gap lengths summing to c has
the same number of arrangements of the labeled slots. There are
T = C(n−1,h−1) such vectors, where C is the binomial coefficient.

Connect each slot to its r nearest neighbors in each direction, 2r < n.
A gap of length at least r interrupts the walk between adjacent honest
slots. With zero or one interruption there is a path through them all.
With at least two, the arcs between interruptions are disconnected,
since a direct edge crossing any such gap would need length at least
r+1 in that direction.

The number of vectors with k specified long gaps is C(n−1−kr,h−1),
by taking r from each first. Terms with kr > c vanish. The exact
probability of connection is

    1 + ∑_{k≥2} (−1)^k (1−k) C(h,k) C(n−1−kr,h−1) / T.

Indeed a vector with j long gaps gets total weight
∑_{k=0}^j (−1)^k (1−k) C(j,k). The binomial identity and its derivative
give one for j = 0 or 1 and zero otherwise.

## Independent cyclic orders

Another graph can use every distinct edge in d independent uniformly
permuted cycles of radius one. This costs at most 2d neighbor operations
per wallet. Repeated edges count once. To bound disconnection, fix a set
of s honest vertices. Color them blue and the other h−s honest vertices
green. For exactly b runs of each color in cyclic order there are

    (h/b) C(s−1,b−1) C(h−s−1,b−1)

colorings of the h indexed positions. Choose the lengths of both sets
of runs and a blue start, then divide by the b possible distinguished
blue starts. The colors are independent of the gaps. To avoid any
edge between colors at radius r, all 2b boundary gaps must be long.
For one order the probability of this particular separation is

    p_s = ∑_{b≥1} (h/b) C(s−1,b−1) C(h−s−1,b−1) C(n−1−2br,h−1)
          / (C(h,s) T).

Use r = 1 for the comparison. Independence gives p_s^d for the union
graph. Any disconnection separates some nonempty set of size s ≤ h/2.
Sum C(h,s) p_s^d over these sizes, halving the term at s = h/2 when
present to count each complementary pair once. Cap at one. This is
an upper bound because a disconnected graph may exhibit several cuts.

## Implications for the experiment

The final two columns use a split probability target of 0.0001 for
illustration. They give the smallest radius meeting the target exactly
and the smallest number of layers whose bound meets it.

| Slots | Passive | Radius two, exact split probability | Two cycles, upper bound | Radius | Layers |
|---:|---:|---:|---:|---:|---:|
| 50 | 5 | 0.02336 | 0.003434 | 3 | 3 |
| 50 | 12 | 0.75464 | 0.14393 | 5 | 5 |
| 200 | 20 | 0.55947 | 0.01731 | 4 | 4 |
| 1,000 | 100 | 0.99975 | 0.09459 | 5 | 4 |
| 1,000 | 250 | >0.99999 | ≤1 | 8 | 6 |

This comparison presumes an ordering mechanism independent of a
pre-existing passive set. A miner choosing members or permutations is
outside that model. Sorting by a miner-controlled value cannot justify
using these probabilities. The experiment has no external randomness
service and makes no uniformity claim about miner choices. A point on
the table measures disconnection, which may expose several subgroup
totals. Individual inference also depends on the amounts, prior
knowledge and which slots remain in each group.

For arbitrary placements the deterministic criterion remains relevant.
Radius r tolerates fewer than 2r removals, at degree 2r. At fixed maximum
degree below n−1, no graph guarantees connection after all possible
removals of that many neighbors. Complete pairwise masking maximizes
this particular protection and costs n−1 neighbors per wallet.

Run `python3 -B research/horizon/connectivity.py` from the project root.
It enumerates the surviving graphs for n = 3 through 9 and all supported
radii, checking the one-order formula and 350 separation probabilities
with rational arithmetic. The [full table](results/connectivity.csv)
rounds only for output. A printed one can be a rounded value or an
uninformative bound. Only the single radius-two order is used by the
original Rust timings.
