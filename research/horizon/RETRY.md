# What happens when several miners solve the same renewal batch?

An exclusive first-ticket decision can leave every miner short of a reply
even when every wallet is online and every message arrives. Allowing
wallets to sign again for the **identical ordered payments** avoids that
failure. Publishing reusable replies also pools successful deliveries.
Anyone holding the full set can then compute the opening before a block
is broadcast, including observers without a ticket.

This is a standalone model of the reply alternative in [the horizon
experiment](README.md). It requires a wallet response after discovery.
It cannot provide instantaneous release upon discovery or offline
completion from the initial payment alone.

## What stays fixed

The model starts with one immutable vector containing a strand, previous
period, policy, and ordered pairs of complete payment IDs and one-use
public keys. Policy includes all batch rules, fees, graph, mask domain
and release mode. Every slot has a distinct payment ID and key. That
does not establish distinct owners. A change to another participant's
payment with the same keys changes the vector too. This is stronger
than pinning a key roster and one's own payment.

Each miner has a separate valid ticket committing to this vector through
its candidate. A wallet checks the entire request, including the winning
ticket and expiry eligibility, before replying. At the first such check it
atomically pins consent across restarts and forks. The model assumes
this durability, authenticated messages, honest validation and correct
masked openings. It uses exact tuple equality and abstract signature
identities. It implements neither cryptography nor disk persistence.
Wallet rollback, two independent copies and reassignment to a new vector
remain outside the guarantee.

| Rule | Wallet consent and response | What one collector accepts |
|---|---|---|
| Strict | Pin the first verified ticket. Resend the same reply only for that ticket. | A complete set signed for its ticket |
| Re-sign | Pin the vector. Authenticate the same masked payload separately for each verified ticket. | A complete set signed for its ticket |
| Portable | Pin the vector. On first verification sign the vector, slot and masked payload once, then return that same signed record on matching requests. | Direct and relayed records for the exact vector |

Portable records would need a separate signature domain, a check against
the enrollment key at that slot and deduplication by vector and slot.
Each collector still needs its own valid work and final master signature.
The portable signature alone does not certify that the wallet checked a
ticket. All three policies use identical masks for an unchanged vector.
Repeated observations give the same one equation in the amounts. The
[component theorem](PRIVACY.md) still applies only to ideal passive masks.
Changing signature scope cannot erase arithmetic already learned.

## Timing and observations

In [retry_model.py](retry_model.py) each request carries a wallet check
time strictly after discovery. A reply arrives later or is lost. Portable
replies may be relayed publicly after receipt, with a specified time at
which everyone receives them. A public cache means this set of visible
messages. No special service is required. Checks after the inclusive
deadline are refused. Replies already in flight can arrive after it.
Ties at a wallet use ticket order. A lost reply still consumes consent.

The model distinguishes five facts.

* **Direct** measures when each miner has all replies from its own requests.
* **Ready** also allows eligible public cache entries and requires that
  miner's ticket. A late value cannot authorize an expired settlement.
* **Pooled** is the earliest time that the union of all private recipients'
  payloads suffices arithmetically, if they cooperate without delay.
  It does not imply an exchange happened or a miner has a full set of
  matching signatures. On-chain checks of the aggregate alone cannot
  enforce a local rule against using pooled payloads.
* **Broadcast** is the first willing miner's announcement of a complete
  block by the deadline. The owner may delay it or keep it private.
  This is a feasibility model with processing folded into event times.
  Network delivery of the block and its acceptance are separate questions.
* **Public** is the earlier of that announcement and the last public
  cache entry. The cache exposes the full opening triple. The master
  publishes the total and seal. These scopes differ.

Examples use three slots and a deadline of 10. Times are abstract.

1. A solves at 1 and reaches every wallet first. It receives every reply
   by 4 and withholds its block. B solves at 3 and receives replies by 6
   if allowed. Strict releases privately at 4 and never publicly.
   Re-sign permits B to publish at 6 or defer to 9. If A never sends
   requests at all, its solution reserves nothing.
2. A receives slot zero at 4. B receives slots one and two at 6 and 7.
   Neither broadcasts. Their union suffices at 7. With portable public
   relays at 5, 7 and 8, B is ready at 7, A at 8 and the total becomes
   public at 8. A third solver arriving at 9 can use that cache, but
   the total was already public before its discovery. Without relays
   neither direct set is complete.
3. If the last of three replies arrives at 11 after a timely request,
   the collector still learns the result then. A complete relay at 12
   discloses it publicly even though no timely block was possible.
   Permanent loss of one slot on every path prevents this reconstruction.

## Conditional availability

Let n be the number of wallets, k the number of tickets reaching all
wallets and m the number of willing publishers, with 1 ≤ m ≤ k. For each
wallet assume a uniformly random first request independent of the other
wallets. Each allowed reply arrives by the deadline independently with
probability p. The m publishers announce when ready and in portable mode
also relay every received reply reliably by the deadline. Other solvers
keep their replies private. No wallet retries a lost reply in this
calculation. Every solver is assumed eligible throughout the window.

| Policy | Probability of at least one timely announcement |
|---|---|
| Strict | m (p/k)ⁿ |
| Re-sign | 1 − (1 − pⁿ)ᵐ |
| Portable | (1 − (1 − p)ᵐ)ⁿ |

For strict consent, one particular miner must be first and receive the
reply at every wallet. Those winning events are mutually exclusive.
With re-signing a particular miner gets all n replies with probability
pⁿ and the m columns are independent. With public relays each wallet
needs at least one delivery among m, independently across the n rows.
For the union of private recipients the corresponding probabilities
are pⁿ under strict consent and (1 − (1 − p)ᵏ)ⁿ under both other rules.

With p = 0.99 and k = m = 2 the illustrative announcement probabilities
are as follows.

| Wallets | Strict | Re-sign | Portable |
|---:|---:|---:|---:|
| 50 | 1.075 × 10⁻¹⁵ | 0.843980 | 0.995012 |
| 100 | 5.775 × 10⁻³¹ | 0.598085 | 0.990049 |
| 200 | 1.668 × 10⁻⁶¹ | 0.250009 | 0.980198 |
| 500 | 4.014 × 10⁻¹⁵³ | 0.013098 | 0.951227 |
| 1,000 | 8.058 × 10⁻³⁰⁶ | 0.00008634 | 0.904833 |

Adding a third requesting miner that withholds replies and its block
changes only the strict announcement probability in this example. It
multiplies that probability by (2/3)ⁿ. Unequal propagation can change it
dramatically. If requests for one willing miner always arrive first,
strict succeeds with probability pⁿ instead.

These are conditional examples, not measured network probabilities.
For instance, if wallet availability is shared across its paths, with
independent per-wallet online probability q, and conditional per-path
delivery probability p when online, multiply all three formulas by qⁿ.
No relay policy handles a permanently missing wallet. The portable
advantage also depends on extra relay traffic. With k verified requests
per wallet the number of distinct signatures is n, nk and n respectively.
Portable can still require nk direct transmissions plus relay traffic.
This model supplies no wire-size estimate for distributing complete
candidates, proofs, retries or relays.

## Reproduction

Run `python3 -B research/horizon/retry_model.py` from the project root.
The script checks timing, losses, repeated requests and vector equality,
then compares exact rational predictions with every choice of first
request and direct delivery subset per wallet at p = 1/2. For each
case there are (k 2ᵏ)ⁿ equally weighted schedules. The table counts
announcements. The script also checks the private union counts and
prints decimal examples. The small schedules test reply collection
independently of the supported Rust batch sizes and graph.

| n | k | m | Schedules | Strict | Re-sign | Portable |
|---:|---:|---:|---:|---:|---:|---:|
| 3 | 2 | 2 | 512 | 16 | 120 | 216 |
| 4 | 2 | 1 | 4,096 | 16 | 256 | 256 |
| 3 | 3 | 2 | 13,824 | 128 | 3,240 | 5,832 |
| 3 | 3 | 3 | 13,824 | 192 | 4,563 | 9,261 |
