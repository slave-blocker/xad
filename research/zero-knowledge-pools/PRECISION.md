# What does it cost to keep the first amount ambiguous?

[Try the two examples in a browser](demo.html). The page is self-contained.
Its optional calculator test uses Node.js without any packages. From this
directory, run `UV_THREADPOOL_SIZE=1 node --v8-pool-size=1 check-demo.cjs`.

The answer depends on what the next validator is allowed to see.
For a rule based only on public limits, **there is an exact minimum
number of unnecessary rejections** in the following two-payment model.
Finer public limits reduce that number, at a cost to confidentiality.

## Two independent Send actions by different owners

Suppose two unrelated owners can each renew an eligible funded output.
The first owner goes offline after sending. The second may act later.
Each owner acts once. Keep the epoch and all other budget constraints
fixed. Assume no additional issuance pressure, no conflict, no intervening
cut and no way to recover more information from the funding graph.
The only constraint under study is a shared room R. A positive renewal
paying the minimum two-atom fee needs a gross debit of at least three.

For each possible first debit x from 3 through R, the actual number of
second sizes that fit is

```text
c(x) = max(0, R − x − 2).
```

These form initial segments of the same ordered list of second debits.
At R = 300 the counts run from 295 down to 0. First amounts 298, 299 and
300 all leave no eligible second amount. Count these as one zero case.
None contributes a feasible ordered pair. There are 296 distinct answers
and 295 × 296 / 2 = 43,660 feasible ordered pairs.

Let the information available about x at the second decision partition
these counts into at most t labels. An observer may see a whole proof.
Here a label means what the subsequent **decision rule** can distinguish.
The second owner can obtain any required proof of its own permitted
amount, but has no witness for the earlier spend. A safe rule must
approve the same set of second amounts throughout a label. The most
permissive choice is the intersection of those initial segments. A label
containing counts 5, 6 and 9 can approve at most five sizes. Even that
best choice loses zero, one and four valid pairs respectively.

## Sharp cost

Write n for the number of distinct counts. For 1 ≤ t ≤ n let
`n = t q + r`, where `0 ≤ r < t`. With `T(k) = k(k−1)/2`, the minimum
total number of false rejections is

```text
t T(q) + r q.
```

* Sort the distinct counts within one label. If the smallest is a,
  the j-th count is at least a+j, starting at j = 0. A class of k
  counts therefore loses at least T(k) feasible pairs.
* For every k, `T(k) + q² ≥ T(q) + k q`. Summing the inequality over
  the labels proves the lower bound. Empty classes may pad the list.
* Give consecutive counts to each label, using t−r classes of width q
  and r classes of width q+1. Approve exactly the sizes guaranteed by
  the lowest count in each. This attains the bound.

[Precision.lean](Precision.lean) proves the sorted-class bound and
constructs the attaining partition, including its exact flattened list.
It proves statements about the class model. Mapping an actual observer,
encrypted evaluation or different evidence system to that model is a
separate obligation. In particular, two different cryptographic
transcripts need not be the same observation to every possible verifier.

| Public labels, R = 300 | Feasible pairs denied at the optimum | Feasible pairs allowed |
|---:|---:|---:|
| 1 | 43,660 | 0 |
| 2 | 21,756 | 21,904 |
| 4 | 10,804 | 32,856 |
| 8 | 5,328 | 38,332 |
| 16 | 2,592 | 41,068 |
| 37 | 1,036 | 42,624 |
| 74 | 444 | 43,216 |
| 148 | 148 | 43,512 |
| 296 | 0 | 43,660 |

These are combinatorial counts. They do not predict typical wallet
traffic. The construction always allows the first single debit up to R.
Whenever the remaining room supports at least one future debit, an
exact public label for the count reveals x in this model. Zero false
rejections would require distinguishing all 296 answers. This agrees
with [room_partition](Visibility.lean).

### A signed example

[The wallet experiment](prototype/master/limits.rs) has an explicit
comparison function for t classes. If the lowest count in a label is
b > 0, the sender proves `gross ≤ R − b − 2`. For b = 0 the public
ceiling is R. The verifier checks the claimed upper bound cryptographically.
It does not need to trust the sender's class selection. A malicious
or unusually revealing choice of limit can worsen privacy or packing.
The common-limit default uses t = 1 whenever it needs the extra proof.

With R = 300, x = 250 and t = 16, the count is 48. Its class starts at
36. The proof certifies an upper limit of 262, so 38 atoms of room are
guaranteed for the next renewal. Two independently signed renewals of
250 and 38 passed on the sparse branch. In the illustrative class policy
the first amount is narrowed to 245 through 262. Additional information
could narrow it further. A 50-atom second debit fits the real account
but exceeds the remaining public guarantee.

### What changes the result

Correlated funding, simultaneous accounting of multiple signed bodies,
another authenticated signal, a private witness provider or an additional
interaction can change what the verifier can distinguish. The model
does not impose a universal lower bound on all possible zero-knowledge
systems. The [signed shared-limit test](prototype/README.md#real-signed-splits)
uses more information than independent classes. It can accept a batch
without revealing any additional per-sender amount class.

[precision.py](precision.py) exhausts all 26,442 partitions of one through
nine distinct counts, then checks every feasible pair at R = 300 for
each listed resolution. The Rust test checks all ordered proposals at
four resolutions including the infeasible ones. In a separate synthetic
study of 1,944 mixed funding cases the group upper bound tightened 1,926
independent maxima and matched 1,584 exact maxima. The cases vary earlier
reductions, different pair sizes, the number of visible sibling positions
and k. They relax which specific ring may use each position.
