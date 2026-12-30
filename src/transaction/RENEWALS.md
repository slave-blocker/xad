# Public solo renewal and confidential ferries

Each mature ordinary receipt from the preceding 16-month period can move
once on its strand, through either route. Both send the entire converted
value less the signed fee to one ordinary address. The owner can pay
themselves. The receipt must leave at least one atom after rounding and
the fee. An unsettled swap lock cannot renew.

## Public solo renewal

Use `renew-public alice 2 HEIGHT INDEX` for self-payment or
`renew-public alice 2 HEIGHT INDEX bob fee 5` to send to Bob. The
[wallet API](../wallet/renewal.rs) is `Wallet::renew_public`. These are
explicit choices. A failed ferry never triggers disclosure automatically.
**Broadcast reveals the converted gross amount, fee and net amount** even
if the transaction never confirms. A public amount can narrow the possible
sources to a single receipt.

The wallet selects 15 passive decoys locally from the older period on
the same strand, preferring other rewards for a reward and other payments
for a payment. Spent decoys remain eligible. All 16 references must be
mature, ordinary, distinct and ordered. Months may repeat. The owner
signs once without contacting those wallets. This route needs no current
funds, registration, snapshot, coordinator, closing work or ticket commitment.
It can confirm in any master of the renewal period, including the first
and last. Ordinary relay and block limits apply.

[Projection tag 9](expiry.rs) carries a gross debit, a debit proof and
an aggregate funding mask. The transaction has one old input and one
ordinary output. Nodes check the public debit against both the ordinary
commitment and the independent funding binding, including the signed fee.
The existing range, rounding, authorization and serial checks still apply.
The debit proof uses the `renewal/solo/v1` domain and the transaction core
with its work field cleared. The optional sender stamp covers the disclosure.
The signature binds the
entire transaction to the strand, sealed period and scale. The block miner
receives the signed fee, at least two atoms. No new money is issued.

The same receipt gives the same key image and debit serial on both routes.
Only one spend can confirm. Existing ferry signatures cannot be withdrawn,
and a conflicting pending spend can prevent relay. After the local node
accepts a solo transaction the console withdraws that wallet's queued
readiness for the receipt. Registration payments can still confirm.
The solo ring does not name the real input, so it leaves the on-chain seat
registry alone. A registered seat can remain listed through expiry even
when the owner has spent it independently.

## Confidential ferry renewal

A complete ferry has 64 members. Each receipt needs a paid registration
in a prior master of the same strand. A miner proposes a certified roster off-chain.
All senders can disconnect after submitting their signed payments.
There is no final sender, release message or decryption authority.

**The wallet waits for every seat to confirm before signing.** Consensus
checks prior registration at settlement. It cannot police when a custom
wallet signs or when a collector learns the total. The chain first records
the actual roster at settlement. Anyone holding all
64 masked contributions can compute the gross total before doing the
closing work or mining a ticket. A registration can be reorganized out
of the chain. Neither a fee nor a confirmation guarantees settlement.

The wallet defaults to the consensus minimum at each step. Registration
burns **one atom per seat** from current funds. Only the excess bid goes
to the miner who includes the registration. Settlement charges **at least
two atoms per passenger** from the old receipt. The miner including the
complete certified batch receives those fees. These can be different
miners. A confirmed registration remains paid across failed matches.
Signing, proposing, closing and relaying earn no separate reward.

## Temporary ferries

The [console](../app/ferries.rs) simulates delivery in one isolated network
session. Select the wallet’s node with `node use`. The [wallet](../wallet/renewal.rs)
keeps the recipient and fee private until signing. The recipient can be offline.

| Command | Effect |
|---|---|
| `renew alice 2 HEIGHT INDEX` | Register or reuse a confirmed seat, wait, sign to Alice and relay automatically. |
| `renew alice 2 HEIGHT INDEX bob fee 5 payer carol registration-fee 2` | Carol pays two atoms to register. Bob receives the renewal less five atoms if it settles. |
| `ferry register alice 2 H1 I1 H2 I2 payer carol fee 5` | Register two seats together for five atoms total. |
| `ferry seats 2` | Show the snapshot and seed when available, then list unused seats by registration height. |
| `ferry cover 2` | Inspect eligible seats, the minimum cover, disjoint capacity and still-unredeemed rosters on strand 2. |
| `ferry cover 2 HEIGHT` | Inspect the construction counts and partition for each settlement in a retained master. |
| `ferry join alice 0 2 HEIGHT INDEX` | Require an already confirmed seat and pin node 0 as coordinator. |
| `ferry ready alice 2 HEIGHT INDEX` | Check the best collector, distinct ready seats, observed settlement history and remaining heights. Follow an automatic batch through confirmation. |
| `ferry choices 2 HEIGHT INDEX [H I ...]` | List candidates ranked by verified readiness. Extra output pairs narrow this preview. |
| `renew alice 2 HEIGHT INDEX with H1 I1 H2 I2` | Queue renewal with two required companions. Put `with` last, after any payment terms. |
| `ferry prefer alice 2 HEIGHT INDEX [H I ...]` | Replace a queued confirmed seat's required companions or clear them by omitting the pairs. |
| `ferry status` | Show pending requests, signatures sent, deadlines and active signed directories. |
| `ferry leave alice 2 HEIGHT INDEX` | Stop future signing. Previous signatures remain valid and a registration can still be mined. |
| `ferry pool 2` | Compare public ferry counts and exact overlap with each linked peer on strand 2. |
| `ferry score alice` | Show observations, ratios and current signature limits for each local node, peer and strand. |

Keep sending wallets open. The console rechecks requests after commands.
A closed wallet pauses signing. An unconfirmed registration created by
the request can be relayed again on a new tip using the original signed
payment. Reusing an existing confirmed seat creates no new payment.
If a fork removes that seat and the request has no payment, the owner
must restore the registration or cancel and restart. The session keeps
a signing guard per strand and output through the current sealed period.
Dropping a batch does not clear that guard. On exit the queue, guard,
submissions and reputation are lost. Check past submissions before retrying.

### How wallets agree on a group

The [matcher](../ledger/ferries.rs) uses a four-master cadence per strand.
At offsets 1, 5, 9 and so on within a period, freeze the set of confirmed,
unredeemed registrations. Use the next master at offset 2, 6, 10 and so on
as the seed. The salt hashes the strand, sealed period anchor, snapshot
master ID and seed master ID. A branch change can replace the result.

1. Separate seats by source category, period, scale and strand. All 64
   outputs may have originated in one month. In each category order the
   primary list by the height that confirmed the registration, oldest first.
   Break ties by hashing the salt, group and output ID, then by output
   ID. Take consecutive groups of 64. Categories with fewer than 64
   registrations wait for another snapshot.
2. Shuffle whole primary groups by hash into balanced buckets of at most
   four groups. Give the first bucket the remaining zero to 63 seats.
   Within each bucket use two independent hash orders to form backups.
   Each backup puts the preceding partition's leftovers first. The second
   also places the first backup's initial group last when there is a
   remainder. Each seat has at most three distinct choices.
3. Add one overlapping roster for each category with a remainder. The
   first backup's initial group covers the primary leftovers and the
   second backup's leftovers. The second backup's initial group covers
   the first backup's leftovers. All three covers use existing rosters.
   Commit the salt, seed height, covered count and the ordered rosters
   of all three covers into one plan hash. This is the round ID. The
   primary uses that ID and each backup derives its ID from it.
4. Carry all unredeemed registrations into the next snapshot with their
   original priority and no new registration fee or PoW. Registration and redemption
   heights come from the current branch, including pruned blocks. Later
   registrations wait for the next snapshot. A redemption invalidates
   rosters containing that seat without disturbing other assignments.

**Minimum cover.** Each roster offers 64 places in one category, so
covering n ≥ 64 compatible seats requires at least `ceil(n / 64)` rosters.
The construction attains this bound in every eligible category. Sum those
minima across categories. Each partition can settle at most
`floor(n / 64)` disjoint groups per category. For example, 10,000 seats
need 157 offers to cover all seats. Only 156 ferries can settle together.
Every seat still needs willing companions. At exactly 64, all three
lists give the same group and one absentee can stall it. Constructing
the plan takes O(n log n) time and O(n) space.

**What consensus checks.** A [57-byte certificate](../ledger/ferries/certificate.rs)
contains the seed height (u64), plan hash (32 bytes), number of covered
seats (u64), minimum roster count (u64) and partition (u8, zero-based).
Integers use little endian. Each batch carries one certificate. Validators
reconstruct the claimed snapshot on this branch, check both counts and
the plan, and require the exact selected roster and ring layout. Duplicate
choices use the earliest partition. All 64 registrations must remain
unspent. The signed directory binds the plan. The closing proof binds the
certificate and current parent. Previously signed payments can settle
after a round changes if the original construction still verifies.

Seats covered by the plan can wait or decline. The certificate proves
membership in a minimum cover. It cannot establish that all offers were
broadcast, that wallets were online or that coverage led to settlement.
The seed producer may have choices affecting the shuffle. Both renewal
routes can repeat months once the ordinary monthly rule applies.

### How close is a ferry to leaving?

A [wallet](../wallet/ferries.rs) can look up a confirmed receipt before
joining. It constructs every eligible full roster containing that seat
using its own branch. `ferry ready` requests signed notices from the local
node and directly linked collectors. Each notice refers to one complete
roster by its directory hash. An owner cannot be added to a different
63-person list without changing the directory.

The wallet independently verifies the notices. A 64-bit mask records the
participating positions at each node. A second report of the same output
at another node adds no seat to the union. Rank candidates by the number
of **other** seats together at one collector, then total ready there,
verified neighbor receipts there and distinct seats across reports. A pinned
wallet considers its selected collector first. The history shown is that
wallet's local experience of the indicated peer on this strand. Unknown
history carries no evidence of successful settlement.

For example, two nodes reporting disjoint sets of 32 and 31 seats show
63 distinct seats across reports and only 32 at the best collector. If a
single collector sees all 63 **other** seats, `ferry ready` reports that
the wallet holds the missing seat. A count of 63 including the wallet's
own seat means someone else is missing. These are counts of outputs
and reporting nodes. They do not prove independent ownership or predict
a probability of confirmation.

After the automatic collector receives the signed payments, the session
tracks the submitted transaction ID and its target height. The wallet
checks its own public pool and canonical ledger on each query. A parent
change can require a new closure and a new transaction ID. An observed
redemption by itself does not identify a particular payment. Closing the
console clears the local tracking data.

#### Signed readiness messages

An open `renew` request automatically signals compatible rosters to the
local node and direct peers on the same tip. A pinned `ferry join` sends
only to the specified collector. A signal names one confirmed public
output. Its [owner proof](../wallet/readiness.rs) uses a separate domain
of the existing Curve41417 Schnorr proof. The signed statement binds
the strand, receipt, partition, directory, current master hash and time.
Neither the recipient nor a spending authorization nor a masked amount
is sent. No readiness message can substitute for a CLSAG signature.

One notice encodes 1 + 12 + 32 + 32 + 32 + 8 + 104 = **221 bytes**.
For one complete ferry a collector receives 14,144 bytes of notices
before framing and refreshes. The [isolated transport](../network/ferries.rs)
bounds each recipient's inbox to 6,144 entries. It uses the shared
simulated clock. Notices expire at an age of 120 seconds or when the
tip changes. After console commands an open wallet refreshes at age 60
seconds or on a new tip. There is no background timer while the console
is idle. A disconnect, wallet closure, change of eligibility or departure
can remove messages from the simulated inboxes sooner. Previously seen
copies can still be checked until expiry.

Readiness carries no fee, reputation points or transaction relay rights.
It signals willingness at the time of signing. Linking the same proof at
several nodes can reveal participation, compatible rosters and timing.
The console separately enforces the wallet's payment signature limit.
A coordinator that already holds a signed payment may finish even after
the corresponding readiness notice expires, if the batch remains valid.

### Narrowing the roster

The [console](../app/ferries/boarding.rs) simulates off-chain signaling.
A passenger can require up to 63 other confirmed seats of the same group.
Only candidates containing **all** the requested seats qualify. A new
passenger can inspect the remaining choices and select a compatible set.
The coordinator sees signals from reachable clients that allow it to
collect. The preview shows the public output list and the highest verified
readiness count at a collector. Merely queuing a request adds no ready seat.

These constraints apply to future signatures until changed or cleared.
They can strand a passenger after a reshuffle or a companion’s settlement.
An observer of requests or successive previews may infer relationships.
The signals carry no spending authority and add no data to blocks.

The [scheduler](../app/ferries/boarding/schedule.rs) compares groups
ready at one collector. It credits a delivered row only at its holder.
Each connected set of overlapping candidates contains at most twelve
rosters, giving at most 4,096 subsets to check. Among complete, eligible
offers the console first maximizes disjoint ferries, then minimizes fresh
payment signatures. Ties favor primary assignments and then more explicit
companion requests. The session's batch limit still applies. With 63
available passengers, qualified wallets may send one advance per round.
With fewer, wallets wait. Each submission is specific to one roster and
one recipient. The console retains it for its original collector and can
use it if the wallet later closes. It reserves one signature slot for a
complete ferry. Once a ferry completes, it drops its local alternatives
for those seats. Signed copies outside the console cannot be recalled.
The ordinary pool rejects conflicting spends. There is no competing
partial transaction in the public pool.

### Miner cooperation

**Agreement** requires a [signed proposal with proof of work](../node/ferries/cooperation.rs)
for the wallet’s current strand tip and partition. Each participant
reconstructs the ordered list of 64 seats and directory from the ledger,
including the current registration check. A miner cannot choose a different
list by finding a better nonce. A tip change expires the proposal even
within a four-master round.

**Propagation** counts distinct direct neighbors of the proposing miner
that acknowledge that exact signed proposal. The [isolated network](../network/ferries/invitation.rs)
delivers the proposal to each running neighbor on the same tip. A recipient
checks the sender's work and signature and independently checks agreement
before solving and signing its own receipt. The wallet verifies the entire
list with the transport's current links and session keys. The collector must
be local or directly connected to the wallet's node. Its neighbors can be
one hop farther away. The verifier rejects self-receipts, repeated keys,
invalid signatures or work, disconnected links and stale tips.

With XAD's length-prefixed SHAKE256 hash H, compressed collector key K and
neighbor key N, the exact statements are

```text
assignment = H("renewal/proposal/v1", partition, roster)
seed       = H("ferry/proposer/v1", K, tip, assignment)
proposal   = H("ferry/proposal-work/v1", seed, LE32(nonce))
delivery   = H("ferry/delivery/v1", K, N, encoded_signed_proposal)
receipt    = H("ferry/receipt-work/v1", delivery, LE32(neighbor_nonce))
```

Each work digest must begin with 12 zero bits. Its signer uses the existing
Curve41417 coordinator proof on the digest. The local search starts at zero.
Any qualifying nonce earns exactly the same weight. Repeating an invitation
recomputes the current count without accumulating votes. Changing the
proposal signature or nonce requires new receipts. Reissuing the same
assignment leaves its history identity unchanged.

The encoded proposal is 5,132 bytes in partition, tip, roster, nonce and
proof order (32 + 32 + 4,960 + 4 + 104). The invitation adds a one-byte
count and at most 64 receipts sorted strictly by peer ID, each consisting
of a u64 peer ID, u32 nonce and 104-byte proof. The maximum is 12,557 bytes.
Wallets reject the earlier proposal format, which omitted the proof of work.

Each interested wallet gets a signed, worked proposal when it signals a
compatible roster. One collector shares the same proposal across live
subscriptions to that roster and tip. Automatic boarding and discovery
request neighbor receipts at 63 or 64 seats together. Manual proposals
can request neighbor receipts earlier. A verified solo
proposal has zero receipts. Each distinct responding key adds one to the
count for that invitation only. At the 12-bit target, one proposal and n
receipts cost an expected 4,096 × (1 + n) hash trials under uniform hashing.
A lookup can repeat work and reveal interest
in a roster to the collector's neighbors. No readiness proofs, payment
terms or signed payments are forwarded with it. One operator can control
several keys. Receipts attest one-hop delivery and agreement within the
simulation. They cannot establish independent operators, later forwarding
or settlement. These puzzles grant no spending authority, extra signature
allowance, mining weight, fees or relay credit.

### Local coordinator history

One proposal per observed group counts within a rolling window of 128
groups for this wallet, local node, strand and coordinator key.

| Observation | Points |
|---|---:|
| Correct signed match | +1 |
| First correct match seen at the seed height or one master later | +1 |
| Successful closing proof | +2 |
| Signed mismatch involving the wallet's seat | −3 |
| Conflicting signed assignments sharing a seat within one partition | −5 |
| Observed discard of a complete collection before closing | −4 |

A proposal from a different authorized partition is a legitimate
alternative. Stale or unauthenticated claims do not affect the score.
A missing passenger or losing ticket incurs no direct penalty. A valid
solicitation without a public settlement still affects conversion ratios.

[Service history](../node/ferries/service.rs) counts each correct signed
proposal as 64 requested signatures, even if some passengers never answer.
This measures requests. The wallet cannot count other people's actual
signatures. Count distinct seats by sealed period and output ID in each
of these ratios.

| Metric | Numerator | Denominator |
|---|---|---|
| Publication | Distinct seats in observed public batches | Distinct seats in accepted proposals |
| Settlement | Distinct seats in those public batches confirmed on this branch | Distinct publicly observed seats |
| Efficiency | Distinct settled seats | Requested signatures, including overlaps |

The console links a submitted transaction to its collector and directory.
The same transaction ID must appear publicly at both the coordinator and
the observing node on the same tip. A local collector uses its own public
pool. Private stems, mere inventory claims and closing proofs earn no
publication credit. Seeing someone else's relayed ferry can establish
live inventory but gives no history of successful collection. The ledger
checks the exact transaction at the closure’s target height. Pruned
records retain 32 extra bytes per batch for this purpose. Earlier compact
batch records missing those IDs require full-block replay. A reorganization
can remove credit. A replacement closure must itself become public.
A transaction mined before a shared observation earns no service credit.

The following thresholds are experimental wallet defaults. One signature
for a complete group is possible even on a quiet strand. To authorize
additional signatures the coordinator must have a positive score, no
observed mismatch, conflict or abandonment in the window, at least one
confirmed public ferry and at least one **currently** shared public
ferry on this strand. Publication and settlement must each reach one
half and efficiency one third. This permits two signatures. Two confirmed
ferries with at least one-half efficiency permit three. Every previous
release counts across coordinators and rounds. Falling below the threshold
can prevent further signatures. A cached submission for the same collector
and directory needs no fresh signature.

For reachable coordinators compatible with all pins, the console ranks
each wallet's experience by clean history, allowed signature count, live
public overlap, integer efficiency percentage and points. It maximizes
the number of ready seats at one collector, then prefers a clean history
across wallets, more verified neighbor receipts, the highest minimum wallet
rating and the highest total points. The lowest node ID breaks a final tie.
Each wallet counts once. This choice uses the shared simulation.
Independent processes would need their own coordination. Reputation has
no effect on consensus, proof of work or relay scoring. A new key can
start over. Even a high score cannot guarantee honest future behavior.

## Registration, fee and state

1. The wallet finds an ordinary mature receipt from the preceding period
   and checks that its value after conversion covers the renewal fee.
   `Wallet::ferry_reservation` solves 12 bits of SHAKE256 work on the
   canonical [seat](renewal/ferry.rs). The seat includes the strand,
   output ID, group and receipt digest. The group binds the boundary,
   sealed parent, scale and source category. The receipt digest binds
   the source record. The owner proves control of its destination key
   over the resulting work digest using the existing reservation proof.
2. `Wallet::register_ferry` signs a current-period payment to the payer's
   own address. A sponsor can pay for several owners via this API. The
   console takes one owner per command. Consensus checks the normal
   current payment, including its CLSAG authorization, balance, funding
   and range proofs. It also checks each [reservation](renewal/booking.rs)
   and a minimum fee of one atom per seat. The master burns exactly that
   minimum and pays only any excess to the miner. The old receipts
   supply no money at this step.
3. The projection uses tag 6 and a little-endian u32 count of 1 to 64.
   Each record adds 120 bytes, consisting of a 12-byte public output ID,
   four-byte work nonce and 104-byte owner proof. The list is strictly
   ordered by ID. The payer's signature covers the list. Relative to an
   ordinary payment with the same dimensions, 64 seats add 7,684 bytes.
   Registration exposes interest in a particular **public old output**.
   Grouping registrations together can reveal an association. No renewal
   destination, amount, key image or directory is included in a seat proof.
4. Nodes track `absent → registered → redeemed` per old output and strand.
   Every transaction reads the parent state. Duplicate effects conflict
   across a block and across the local pool. The union of the four source
   rings in a batch must contain exactly 64 distinct registered seats.
   A successful batch consumes them all together. Neither a proposal nor
   an abandoned submission consumes a seat. A redeemed ID remains marked
   until expiry. An absent, same-block or redeemed seat fails validation.

The [ledger](../ledger/mod.rs) applies changes only after block validation.
A fork rebuilds the registry from the retained branch. [Local compact
records](../ledger/compact.rs) preserve registrations and redemptions
under versioned pins. A pruned master containing a ferry also records the
validated per-passenger minimum in one byte and one construction
certificate per batch. Local recovery checks the amount burned against
the registered seats and reconstructs the certified lists for redemptions.
Only full replay can independently check all payment proofs and bids.

At a cut, even an unused registration needs the old receipt witness to
replay its owner proof. Live seat state clears at
each period boundary because all those old sources expire. Full replay
of a retained period starts with an empty registry and uses authenticated
old records. Local pruning cannot authorize a new registration.

## Manual groups

The miner runs `ferry propose STRAND HEIGHT INDEX [CHOICE]` using a choice
number from `ferry choices`. The first distinct choice is the default.
An owner runs `ferry review NAME NODE STRAND HEIGHT INDEX HEX` on the invitation
including its receipts. This updates local observations without spending. Use
`renew-share NAME STRAND HEIGHT INDEX [TO] [fee FEE]` to sign independently
for the first assignment. This is the primary when assigned, otherwise
the first backup. For a different choice, supply the matching raw roster.
The manual path allows one signature, does not require other passengers
to be online and cannot ensure that they will join.

For a raw list, `ferry roster STRAND HEIGHT INDEX ...` takes exactly the
64 assigned pairs. Pass its bytes as `roster HEX` immediately after the
index in `renew-share`. Both signing paths check the wallet's current
assignment, registration, source category, maturity and directory.
The wallet hashes the round ID with all 64 receipt digests in output ID
order. It uses this seed to shuffle the outputs, takes four groups of 16,
then sorts each ring and the list of rings for canonical encoding.
Even the same 64 seats can form different rings in a later round.
A signature binds one directory and cannot move to another. The
registration survives the shuffle and earlier signatures still count
toward the wallet's limit.

Each owner signs one 1 → 1 payment for the converted receipt less
the fee. The wallet requires a positive remainder, so the smallest receipt
it can renew at the default bid is three atoms after conversion.

Consensus reconstructs the directory from four disjoint, ordered 16-key
rings, one source category, strand, scale, boundary, sealed parent and
ordered records. A single-month ring reveals the source month of every
payment in that ring. The member signature binds that directory, payment,
fee, [work stamp](WORK.md) and share digest.

## Closing a batch

The [v14 encoding](WORK.md#version-14-wire-format) stores the four
distinct rings once, in sorted order. The 64 references take 232 bytes.
Another 16 bytes identify the passengers' rings in submission order, four
two-bit indices per byte, lowest bits first. Each ring must occur exactly
16 times. Reordering the directory or changing the passenger counts is
invalid.

Each passenger signs a one-input, one-output payment. The decoder adds
that passenger's public fee commitment to the output commitment to
recover the pseudo-output. The aggregate debit proof binds all 64
reconstructed pseudo-outputs in order. The node still verifies each
individual payment, signature, bid and work stamp.

With 64 one-byte bids and no scale reduction, the signed batch is
712,248 bytes. The [rollover tests](renewal/tests.rs) compare every
reconstructed payment with its original signed bytes. Larger bids or
conversion proofs can increase the total.

The collector runs `renew-add HEX` for each submission. It verifies
the share digest, individual payment, work and conflicts. The order of
payments may differ from the public roster. After receiving all 64,
run `renew-close STRAND DIRECTORY` and `renew-submit STRAND DIRECTORY`.
The collector checks both aggregate openings before starting the closing
search. The completed proof stays with the batch so repeated submissions
on the same parent have the same transaction ID.
The [collector and verifier](renewal.rs) compute the same work statement
for directory D, encoded certificate A, parent P and next RandomX difficulty d.

```text
prefix[0] = D
prefix[i] = hash("renewal/link/v11", prefix[i-1], signed_payment_id[i])
            for i = 1..64
S = hash("renewal/close/v3", D, prefix[64], A, P, little_endian_u64(d))
C = hash("renewal/close-work/v1", S, little_endian_u32(nonce))
```

C must start with 23 zero bits. The miner includes C in the ticket before
searching for RandomX work. The payment contains the nonce and C. The
[block verifier](../block.rs) checks that the ticket names C. A ticket
can name a batch that does not make the block. Under independent uniform
hashes, a 12-bit search averages 4,096 attempts and a 23-bit search
8,388,608. Neither counts as RandomX work or buys expansion. The lowest
of all 64 optional sender work levels applies to the batch. Fee ranking
uses the total signed bid per serialized byte.

Automatic ferries close and submit when the group signs. The miner uses
public relay entries at `merge prepare`, then `merge load` and `merge try`.
Wait for a private stem to become public before preparing a ticket.
On a new parent the old close expires. The next prepare retries closing
automatic groups, which may need time to relay before another prepare.
For a manual batch repeat close and submit. The same 64 payments can be
used while eligible under the same sealed period. A removed registration,
replaced seed, spent input or expired source can invalidate the batch. Session queues
and submissions are in memory. Dropping a group cannot withdraw a payment
already sent to another party.

## What the collector and the block reveal

Each pair of destination keys derives a [Diffie–Hellman pad](renewal/masks.rs)
for the directory and pair positions. Endpoints add and subtract that pad
in the amount and two mask fields. Their sums reveal the gross integer
M and aggregate masks to the collector. The block contains the gross
total, fees, spent set, signed share digests, aggregate proof and audit
opening. It omits the individual shares. A bad contribution can prevent
assembly even when its digest is signed correctly.

For any participant i, knowing M and the other 63 gross values determines
`value[i] = M − sum(value[j] for j ≠ i)`. This holds regardless of how
the aggregate was released. Fees and per-seat work price registration
but cannot prove independent ownership. A seat can appear in many proposals before settlement.
The protocol does not charge per failed proposal or prevent information
leakage across overlapping groups. A miner can withhold the batch after
learning M. There is no guarantee of delayed disclosure, permanent
confidentiality or eventual settlement.

Validators check each of the 64 signed bids independently, then check
their sum F against the transaction header. The minimum F is 128 atoms.
A bid of three cannot make up for a bid of one. A passenger who signed
an older one-atom renewal must sign again under the new rule.

For gross amount M and renewal fees F the outputs sum to M − F. The
miner receives F in addition to the subsidy. The master debits M from
the prior pool and credits M to the new pool before accounting for
issuance. Registration fees already settled in the current pool and are
never counted again. The existing public integer checks, conversions,
credit proofs and aggregate opening checks still apply. The registration
proof provides no independent guarantee of monetary safety.

For a miner paying registration bid B for k of its own seats, paying
their renewal bids F and mining both blocks, the ferry cash flow is
`−B + (B − k) − F + F = −k` atoms. A self-funded 64-seat batch costs
64 atoms even at higher bids. This excludes the ordinary block subsidy,
other passengers' fees, outside sponsorship and unrelated transactions.
No ownership test or additional issuance is needed. A minimum-bid
registration leaves no direct fee incentive for its inclusion.

## Rollover and availability

Each new 345,600-master period starts with no current funds. A quiet
strand can produce coinbase-only masters. A registration needs a mature
current payer, a complete current ring and a mature old source. The first
reward qualifies after 60 confirmations, possibly including dependent
[side confirmations](../node/MATURITY.md). With only local confirmations,
the earliest registration funded by that reward is at offset 61.
The first eligible snapshot then includes master 61. Consensus uses
master 62 as the seed and can first settle at 63. The final snapshot is at offset
345,597, the seed at 345,598 and the last two settlement opportunities
at 345,599 and 345,600. Start well before that snapshot. The wallet
refuses to create a new paid registration after it. A public renewal can
still confirm through offset 345,600. No fee extends expiry.
Conditional swap outputs must settle in their funding period.

A complete group occupies one payment slave. The signed master records
64 key images. A block carrying just this group and the coinbase has a
2 MiB minimum weight limit to accommodate conversion proofs. Mixed blocks
follow the standard dynamic limit. Batch tags 5 and 7, earlier boundary
seals and earlier snapshot pins are incompatible. Use a fresh isolated chain.
Blocks without solo renewals retain the certified-ferry wire encoding.
Upgrade all nodes together before using public renewals.

## Local verification

The [tests](renewal/tests.rs) exercise 64 authenticated notices at four
nodes, including a split roster, replay, withdrawal, disconnect, heartbeat
and expiry. The readiness fixture uses verified spend openings for older
receipts. A separate payment test uses 64 outputs from the same month,
a sparse synthetic parent at the rotating height boundary, real registration
and payment proofs and a simulated ticket digest for the full batch.
A separate test checks a closure commitment with real RandomX.
These tests do not simulate entire
16-month periods or establish safety against colluding owners.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --all-features --lib --bin xad -- \
  --include-ignored transaction::renewal ferry app::ferries app::renewals
```
