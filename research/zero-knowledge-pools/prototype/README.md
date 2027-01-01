# One Send with hidden master balances

The sender presses **Send** once. Nobody needs a previous sender's
opening. A miner can advance both hidden balances by subtracting and
adding the same signed value. The miner packages the public checks
and any attached proofs in one signed monetary section. There is no
conservation reward.

**What works in the experiment** is public verification of a constrained
update, under the stated assumptions on the transactions, their parent
records and any range proof. An eligible solo can succeed even when
summing v15 reservations would refuse it. A private amount can still
be inferred from a revealing ring, fee, bound or history. The tests
provide no guarantee of secrecy against full replay, and the proof
cannot establish its own soundness under total cryptographic failure.

This is a research module for the local paid-checkpoint tree at
`06769b62127e3103b0c22531adfbf21caa38c485`. The prototype has its own
accounting state and wire section. It does not activate a protocol
change. Issuance is per strand. Figures below use integer atoms.

## What happens at Send

1. **Ordinary payment.** Use v15 unchanged. No new fields, proof or
   round trip. A fee transfers value to the miner.
2. **Solo renewal.** The wallet knows its own spend, the new output
   opening and the public history. It sends the original-format
   transaction, optionally followed in the same packet by a
   Bulletproofs+ statement. None of the 15 decoy owners participates.
   The recipient can be offline. There is no second signature, private
   amount handoff, matching payment, ferry or future wallet callback.
3. **Miner.** Check the transactions and their conflicts, compute
   safe upper limits, bind the resulting monetary section to the body
   and sign with the ticket key. The only possible payouts are
   `miner = scheduled subsidy + validated fees` and
   `zerosync = independently earned checkpoint award`. The latter
   can be zero. The paid network still divides the miner's reward into
   16 outputs. One prescribed extra output is allowed for a positive
   ZeroSync award. A conservation payee has no slot.
4. **Verifier.** Rebuild the proposal from the retained view, ticket,
   ordered transaction bodies and coinbase. Verify the signed section.
   Update the commitments and public bounds. The user need not be
   reachable. Requeuing the same packet under a different miner was
   tested on an alternative parent in the same epoch. A different
   anchor, expiry, a conflict, or a smaller budget can invalidate it.

The sender's supplementary statement, if needed, is made **at Send** and
included **at the master**. The principal design has no privileged block
prover. The proof of the whole constrained transition consists of the
checked transactions, these statements and the deterministic integer
checks. There is no constant-size aggregated proof in this design.

### A 300-atom example

The upper limit of the previous ring is too loose. There is public room
for 300. The wallet has a valid 250-atom debit, including a two-atom fee.
It proves `3 ≤ D ≤ 300`. The recipient obtains 248. The point subtracted
from the older balance commits to **250**, even though the public
calculation has to allow for **300**. An observer can see the fee and
the upper limit. The limit alone leaves 298 integer possibilities.
That number does not measure anonymity or possibilities surviving the
rest of the transcript.

A later renewal for 50 fits the actual balance but would fail if the
first used 300. Treating every first debit in the range identically
therefore has an availability cost. The [precision study](../PRECISION.md)
quantifies this and tests optional narrower limits. The default chooses a
common limit from public information without consulting the private amount
to choose a disclosure class.

## What public replay computes

Write `C(v,r) = v H + r G` for the pinned Curve41417 commitment. For
each checked solo the transaction has one positive output with value
`net` and a visible fee `f`. Its signed pseudo-output equals
`C(net,r) + f H`. Summing the pseudo-outputs gives the commitment
`D` to the gross amount crossing this master. Ordinary transfers
contribute zero. If `P` and `Q` are the old and current commitments,
the update before expiry is

```text
P' = P − D
Q' = Q + D + (subsidy + earned ZeroSync award) H
P' + Q' = P + Q + (subsidy + earned ZeroSync award) H
```

All validators can compute these points. They do not have to open them.
A payment splitting one input into two outputs does not cause two
possible ledger executions. Its existing payment check enforces one
input/output balance equation. Aggregate checks exploit that invariant.
Merely writing the point identity does not prove a nonnegative debit,
entitlement, or a sufficient balance.

At a seal (every 345,600 masters), include the last master, expire
`P'`, move `Q' − reduction H` to the prior account and start current
at zero. A period containing any private movement must leave enough
room for all remaining subsidies under the v15 no-reduction rule. A
quiet period's gross is its public issuance. Its reduction is the
excess over 182,374,487,137. The first seal fits automatically. At a
reduction each surviving amount uses its individual rounded-down
conversion. A zero reduction leaves it unchanged. The ordinary v15
scale still carries the preceding shortfall.

The checkpoints, positions, individual fees, miner allocation and fee
sum, renewals, rings and their timing remain public. Even hiding each
fee field would leave the total inferable from the miner reward.
Immediately after a reset a balance is known to be zero. Before any
renewal the new balance equals visible issuance. With a known opening,
a singleton debit set or a later exact disclosure can determine balances
and charges. There is no explicit old balance, new balance, renewal
debit, expired amount or live stock in the new monetary section. **Keeping
the old v15 pool report alongside it would defeat this experiment.**

### Integer bounds instead of a split search

Let A be the opening old amount, M the cumulative gross already renewed
in this period, and I the exact public issuance so far. The accounts
represent `A − M` and `I + M`. Keep lower and upper bounds on A and M.
For new gross in [lo, hi], verified eligible and distinct funded sources
give `M + gross ≤ A`. This is the essential link to the payment layer.

```text
newLowM  = lowM + lo
newHighM = min(highA, highM + hi)
newLowA  = max(lowA, newLowM)
stock before the step ≤ highA + I
```

Recompute the heights and ages. Check the paying strand, verified
checkpoint, eight ticket tips, coverage, settlement status, actual
coinbase amounts and payee. Require the previous stock bound plus the
mining reserve and new award to fit 184,467,440,737. In an active period
require `I + new issuance + newHighM + remaining scheduled subsidies`
to fit the retained limit. At the seal replace A's bounds by the
resulting gross bounds less the common reduction and set M to zero.
[Constraints.lean](../Constraints.lean) connects this rule to the pinned
integer ledger, including the 264,000 to 6,000 subsidy change, the
bounded height rollover, expiry, stock identity and credited payments.

If even `highA + I + new issuance + remaining subsidies` fits, the
retention test needs no new statement about the size of the renewal.
Otherwise first use the public source limits. If necessary the wallet
proves two 64-bit nonnegative slacks, `gross − fee − 1` and
`upper − gross`. Public, domain-separated mask shifts bind the proof
to the transaction ID, bound and column, including zero-valued slacks.
Changing the amount commitment, stated limit or transaction ID failed
verification.

**Stricter integer option.** For the whole public interval model, funding
of every compatible old debit and fee follows exactly when both hold

```text
hi = 0  or  highM + hi ≤ lowA
ordinary fees + solo fees ≤ I + lowM + lo
```

`verify_universal` rejects if this additional comparison fails.
`audit` reports it separately. The normal constrained verifier can
also accept via distinct funded sources when the rectangular bounds
are too wide. Proofs of necessity and sufficiency are in
[Ceilings.lean](../Ceilings.lean). Neither mode can show that an
arbitrary disconnected private claim actually falls inside its stated
range after loss of binding.

### Real signed splits

[Catalog](master/splits.rs) derives a joint nominal ceiling S from
earlier checked transactions and retained parent limits. If a pair is
positive, one selected output is at most `price(S−1)`. Two together
are at most `min(price(S), 2 price(S−1))`. For a reachable pair, put
the first bound and the difference between the two bounds in a list.
Use only the first for a single eligible sibling. A singleton has its
own bound. Take the k largest entries over the union of candidate slots,
cap by the sum of individual bounds and apply the stock test. The second
entry bounds **additional** joint use. An individual second payment need
not be that small.

This takes a scan of 16 references per solo and a sort of at most 16k
entries, with linear extra space. The proof of the bound permits
heterogeneous groups. It assumes correct parent grouping, distinct true
positions and the appropriate price. The relaxation ignores some ring
incidence and fee restrictions. It is not generally tight. The original
[sharp repeated-ring result](../ACCOUNTING.md#a-sharp-bound-for-repeated-solo-rings)
gives an important special case.

In the signed fixture eight ordinary payments each spend a 375-atom
reward and pay one atom in fees, producing pairs of 100 and 274. Fifteen
owners independently renew against the same 16 candidate slots. The
ordinary split order is shuffled. No old output opening goes to the miner.
The separate upper sums give 5,610. The joint bound is 2,991, the
actual gross is 2,718, and the numerical fixture leaves 2,992 of
guaranteed retention headroom. It passes the source-based test. Its
broad earlier history fails the stricter universal test. The numerical
prefix is synthetic and the retained records use a sparse test parent.
These are real signatures and payment proofs on that view. No likelihood
of this ring pattern or complete historical reachability is implied.

The example treats all payments in one proposal together. A solo can
be submitted independently. Combining statements at the master does
not require co-signing or waiting for a particular payer. Across
masters the four endpoints can discard useful shared constraints.
A future implementation would need a canonical, branch-bound catalog
and a policy on how long to carry those correlations.

## Comparison with a private prover

The separate exact mode evaluates the same linear operations on secret
integer openings and publicly on Curve41417 points. A wallet can attach
a 128-byte encrypted note in one submission. It contains the gross debit
and the new output's mask, encrypted to a previously known service key.
The service authenticates the note against the transaction, new output,
fee, scale, epoch and strand, and checks both the ordinary commitment and
the normalized funding binding. No such note is generated or transmitted
on the main path.

The **unpaid worker** needs those openings plus the prior private
account, including recent locked renewals. It computes a single
Bulletproofs+ proof of these four nonnegative slacks

```text
old − new gross debit − still locked old claims
current − still locked current claims − ordinary fees
capacity − parent's mining reserve − new award − old − current
current ceiling − current − new gross debit − new issuance
```

Here “new gross debit” means the sum of renewed principals including
their fees. Ordinary payments do not migrate value. The current ceiling
is the retained limit less future subsidies for an active period, and
capacity in a quiet one. Aged rewards split and round per slot. The
private hold records cover renewal net amounts and the two reward
classes. Ordinary output maturity is also enforced by the signed
transaction's input checks. The miner signs the resulting proof. A
verifier can check it without the private worker, including after the
worker and the notes are dropped in the test. A proof copied into a
newly signed different proposal fails.

The service can learn the exact numbers, withhold work, lose its
state or reveal information useful for linking ring members. A static
delivery key also gives no forward secrecy for saved notes. This
comparison does not meet the no-partner goal. No service is running.
There is no automatic transition between these two accounting modes
or fallback prompting the user to disclose openings.

## Sizes

Measured with the pinned serializers. These are isolated monetary
sections, excluding the existing ticket, body, checkpoint and block
framing. A net change to deployed block size has yet to be measured.

| Item | Bytes |
|---|---:|
| Unchanged ordinary 1-to-1 transaction | 10,414 |
| Signed solo before / after a nonzero previous reduction | 10,414 / 15,306 |
| Additional proof when source limits suffice | 0 |
| Optional two-value range proof | 1,041 |
| Public limit accompanying that proof | 8 |
| Wallet packet with a proved limit and an unreduced solo | 11,463 |
| Signed constrained monetary section, no solos | 129 |
| Same section, one solo without / with a proof | 130 / 1,179 |
| Same section, 15 solos without extra proofs | 144 |
| Separate exact proof, four values | 1,145 |
| Signed exact monetary section | 1,270 |
| Exact comparison only, private delivery per solo | 128 |

The constrained section costs `129 + k + 1,049 p` bytes for k solos and
p attached proofs. The base is a four-byte format tag, two u64 amounts,
a mode byte, a u32 count and a 104-byte ticket signature. Each solo has
a flag. The exact section omits the count and contains the one proof.
Decoders reject noncanonical fields, missing bytes and trailing payments.

[Verification output](verification.txt) includes sample durations.
The single-send measurement includes ordinary renewal construction and
its optional proof. Section verification begins after proposal checks.
Exact proving starts after collecting the openings. These timings include
different work. They are single-run diagnostics affected by warm caches
and the machine.

## What survives pruning

A public snapshot contains the strand, parent ID, sealed anchor, calendar,
two points, public bounds in constrained mode, and at most 59 reward rows.
After a payment has aged out no private net commitment is needed for
that hold. At most nine such points are retained. The test snapshot with
59 reward-only rows is 1,719 bytes. Each retained net point adds 52.
A 96-step arithmetic fixture crossing height 2,419,200 and rolling
back to 1,036,801 reached 2,187 bytes with all nine net points present.
At each step it opened the four checks locally and compared them with
the public points, balances, stock equation and numerical bounds.
This additional fixture uses synthetic commitments and funds.
Restoration requires a digest already authenticated by independent
validation. A peer cannot establish that trust by supplying a matching
snapshot and digest.

The separate XAD retained view must still supply the validated slot
records, spent images and serials, origin limits, lock status, wallet
scan data, ancestry and checkpoint history. Grouped replay needs the
catalog corresponding to those slots. The signed split test drops the
original payment bodies and uses the catalog and retained records.
The 61-step run compares public replay from genesis with replay from
a pinned height-59 state and the last two monetary sections. A competing
anchored fork, stale packet after cutoff, altered pin and duplicate
debits are tested separately. The experiment does not solve independent
bootstrap from a previously untrusted pruned snapshot.

## Assumptions and limits

| Question | Result |
|---|---|
| Can an observer simply read the exact balances or renewal total? | The proposed section omits those fields. Its bound checks can preserve ambiguity. Public data or side information can still force a unique answer. |
| Can a validator update the commitments without openings? | Yes in both modes. Only the exact mode requires a holder of prior private openings to generate its next proof. |
| Can every funded solo always fit? | No. Upper limits may be loose, competing submissions change room and an active period must still leave its scheduled reserve. |
| Can the reward schedule be checked? | The miner, fees, prescribed ZeroSync beneficiary, actual checkpoint coverage and settlement are checked. The fixture uses a verified 20-master packet and real RandomX work. The native reference settlement is a separate ticket with the same monetary transition. |
| Does this replace the independent safeguard after all cryptography fails? | No. The interval theorem covers each represented numerical world. Binding, correct coverage and the link to authorized receipts cannot be inferred from that theorem. |

The construction reuses the pinned payment verifier (including ring
selection checks, CLSAG, ranges, compact funding and serial conflict
checks), the ordinary commitment and BP+ implementation. Correctness
requires that spendable amounts, real positions, eligibility, the two
amount representations and their public ceilings agree. The private
worker checks each delivered opening against both representations.
The master BP+ proof itself concerns the Curve41417 commitments. It
adds no independent public proof equating every funding binding to
its ordinary commitment. No security reduction, simulator for the whole
transcript, timing analysis, audit of the cryptographic implementation
or guarantee of a 16-way posterior anonymity set is supplied.

The accounting comparison deliberately replaces the v15 reservation
transfer with the actual gross transfer. It retains the scheduled
issuance, caps, fees, cut rule and no-reduction guard, while the
balances, expiry, later award room and admission decisions can change.
The v15 reservation trail is not applied on top. The public rule still
needs the full node's parent validation, work and fork checks, ages,
weight and packing limits, retained conflict index and archival checks.
Most tests use synthetic tickets with real ticket signatures and sparse
views. Only the payment fixture for ZeroSync also checks real ticket
work. The experiment runs entirely in a test harness.

## Reproduce locally

From the repository root run the following sequentially.

```sh
bash research/zero-knowledge-pools/verify.sh
bash research/zero-knowledge-pools/prototype/run.sh
```

The [test harness](run.sh) exports the pinned source with local
`git archive`, copies the existing offline Cargo index and crates
from `target/zerosync-native-bootstrap/target/cargo-home/registry`
and links the repository's existing RandomX library under `build`.
It uses Rust 1.88 from `target/horizon-lab/toolchain/bin` when present,
or the installed toolchain. It exposes two helpers in that disposable
copy so the test can construct a standard paid coinbase and sparse
reward parents. It registers [master](master/mod.rs) as a test-only
transaction submodule and runs [the tests](master/tests.rs) offline
with a single job and one test thread. The scratch directory is removed
on exit. No dependency fetch, chain service or workspace protocol edit
is required.
