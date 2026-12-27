# Renewal batches with a one-block lid

A wallet spends current funds with one or two inputs and one or two
outputs. **Only a complete renewal batch may move value from the older
16-month period.** The previous standalone tag is invalid. No miner,
swap, invoice or wallet command has a separate renewal path.

## What the wallet sends

The wallet identifies an unlocked old receipt locally. It needs a positive
amount after conversion and the chosen fee. Each of the first 63 submissions
contains one signed 1 → 1 payment and a masked contribution.
The CLSAG statement includes the directory ID, a digest of the share,
the fee bid and the sender's [work stamp](WORK.md).
These senders can disconnect after submitting their signed payments.
The 64th sender keeps one
masked contribution private until checking the ticket.
Neither the source index nor private opening should accompany it.

`Wallet::renewal_submission_to` takes the recipient's public address.
`Wallet::renewal_submission` uses the sender's own address. Both send the
converted amount minus the default one-atom fee to a single new output
on the same strand. `Wallet::renewal_submission_to_with_fee` takes an
explicit bid of at least one atom. The sender chooses the destination and
fee before signing. The recipient needs no online session or follow-up message.

## Temporary ferries

The [console](../app/ferries.rs) runs both rounds on its isolated network.
Select the wallet's node with `node use`. The coordinator can be that node
or a directly connected peer. A node that also mines can coordinate a
batch without a separate service. Its payout wallet can volunteer for
the lid if it owns a qualifying receipt.

| Command | Effect |
|---|---|
| `ferry join alice 0 2 HEIGHT INDEX` | Reserve an ordinary seat with coordinator 0 on strand 2. Renew to Alice at the default fee. |
| `ferry join alice 0 2 HEIGHT INDEX bob fee 5` | Instead pay Bob the net receipt at a signed fee of five atoms. An offline address works too. |
| `ferry lid carol 0 2 HEIGHT INDEX` | Reserve the closing seat. The same optional destination and fee apply. |
| `ferry status` | Show occupied seats by month, whether a lid volunteered, and each signed directory. |
| `ferry leave alice 2 HEIGHT INDEX` | Cancel a reservation before signing. |
| `ferry score alice` | Show Alice's local experience with each coordinator this session. |

1. **Reserve.** The wallet checks ownership, maturity, unspent state and
   the net amount. It keeps the destination, fee and work level locally.
   The [reservation](renewal/booking.rs) identifies an old output and proves
   control of its one-time key for one random round and role. The wallet
   solves a 12-bit SHAKE256 puzzle over that reservation and signs the
   result. The coordinator and wallets check it before accepting the seat.
   A reservation cannot authorize a spend. One wallet can reserve multiple
   distinct receipts.
2. **Match.** One waiting group per coordinator, strand, period and category
   accepts 63 ordinary seats and one lid. Each seat lasts five minutes
   on the simulated clock advanced by `tick`. Closing the wallet or losing
   its link cancels an unsigned reservation. A new volunteer can replace
   it. A full ferry waits for the participants' strand tips to agree.
3. **Sign.** Wallets check the reservations against their own ledgers and
   reconstruct the [same four rings](renewal/ferry.rs). In each old month
   sort the four outputs by height and index. The first output of each
   month goes into ring one, the second into ring two, and so on. The
   console shuffles signed ordinary submissions before sending them to
   the collector. Only the lid gets the prefix digest to sign. At level 0
   all 64 payments are signed without a second puzzle. Reservation bytes and
   scores stay outside blocks and the public mempool.
4. **Mine.** Use the coordinator's existing `merge prepare`, `merge load`
   and `merge try` commands. On a matching win, the lid wallet checks the
   actual ticket on its node. The console sends its reply to the
   coordinator and submits the completed transaction for ordinary relay.
   Let the private stem become public before `merge finish NAME`.
   The normal inclusion rules still apply. After a missed parent,
   preparing again refreshes only the lid for the same prefix.

**After signing, the seats are fixed.** Keep the lid wallet open and
connected. Closing it discards the local ferry. Reservations and active
rounds are in memory. Dropping a group or restarting cannot revoke signed
payments. Avoid signing the same receipt for overlapping groups. Different
aggregate totals can disclose more than a single total.

**Privacy limits.** The roster reveals which old outputs volunteered,
including the lid role. It contains no amount, recipient or spending image.
Signing a reservation proves control at that moment. It cannot guarantee
that a participant will finish or that its receipt is still unspent.
Keep reservations separate from signed payment delivery. A coordinator
that can correlate senders across both rounds may link an old output to
a renewal. Shuffling within a local simulation gives no network anonymity
guarantee. Anyone knowing 63 amounts can deduce the last one.

The console counts each successfully closed group once per wallet and peer.
Its local score adds one for closure, deducts one per two reservation
timeouts and deducts three for an invalid roster at a matching tip.
Timeouts can also mean low demand. Mining luck never enters the score.
It is a local service hint, separate from public relay reputation and
consensus. Neither score establishes that peers are independent.

## Manual groups

Manual groups use an output ranking and skip the reservation round.
The same expansion and closing rules apply to both paths.

Use `renew-share NAME STRAND HEIGHT INDEX [TO] [fee FEE]`. For example,
`renew-share alice 2 HEIGHT INDEX bob fee 5` sends the converted amount
less five atoms to Bob. Omit `bob` to renew to Alice. The fee can also be
written as `0.0005XAD`.

In this manual path the wallet ranks old outputs by height and index
within each month. Public
rewards, the first output of each unlocked two-output split, and other
unlocked credits have separate rankings. This keeps both sides of one
split out of a single group. Each group uses four consecutive ranks across
16 months. The wallet keeps spent outputs in the rankings. Otherwise two
wallets could compute different groups using private spend information.

The verifier checks four ordered rings of 16 distinct destinations from one
category, with one member per old month in each ring. It recomputes the
directory from the strand, scale, boundary, sealed parent and ordered
source records. The 32-byte parent in the signed transaction identifies
the current period even when its block numbers repeat.
The particular rank grouping is wallet policy. A verifier cannot assume
every participant followed that policy. A signature binds one submission
to its chosen directory.

## Closing a batch

The collector accepts exactly 63 ordinary contributions through
`RenewalBatch::append`. It gives the last sender just the 32-byte
`prefix()` digest. The sender chooses the destination and fee and calls
`Wallet::renewal_lid`. Its `PendingLid` stays local. Only the public
`RenewalLid` goes to the collector. The collector calls `close`, which
checks the parent, the remaining ring slot, directory, conflicts and
signature. All 64 authorizations use CLSAG. The final one signs a
different statement for each parent. After validating the lid, the
collector solves a separate **23-bit closing proof** for the miner.

Let D be the directory digest, P the current tip of this strand (including
its boundary seal when applicable), and d the next difficulty from that
parent's local history. Use the existing length-framed XAD hash and the
transaction ID of each complete signed member.

```text
link(a,b) = hash("renewal/link/v10", a, b)
prefix[0] = D
prefix[i] = link(prefix[i-1], id[i])       for i = 1..63
L = hash("renewal/lid/v1", D, prefix[63], P, little_endian_u64(d))
C = hash("renewal/close-work/v1", id[64], little_endian_u32(nonce))
require at least 23 leading zero bits in C
```

The first 63 members use D in the member projection. The last uses L.
The signed ID of member 64 therefore binds all 63 earlier payments in
order, P and d. The seal carries P, the fees, all 64 stamps, the four-byte
closing nonce and C. The validator reconstructs L from its own chain,
checks each stamp and recomputes C before verifying the payment proofs.
The period anchor remains a separate check. The closing target is fixed
independently of d. Only the RandomX ticket contributes to strand work.
Anyone can verify the closing proof. It cannot identify which computer
performed the search.

## Ticket and opening

Before searching, pass the completed groups' C values to
`Candidate::bind_renewals` or `MergeRequest::bind_renewals`.
A ticket with commitments appends a little-endian u32 count and 1 to 512
strictly increasing 32-byte digests. The default network uses master format
0x40 for renewal tickets and 0x50 for ordinary tickets. The earlier
version 2 network uses 0x68 and 0x78 respectively. Both native RandomX
and the Monero auxiliary commitment cover the list.
The list adds 36 bytes for one group
and 32 bytes for each additional entry. The console includes local
closed groups first and fills remaining slots by public fee rate.
A miner can commit to candidates on multiple strands. Only
groups covered by the winning ticket can be included. Unused entries
are allowed because the winning strand is unknown before the search
and a sender might be unavailable.

The miner keeps the signing key and calls `RenewalBatch::request` with
the winning solution. The [lid wallet](renewal/release.rs) receives the
public ticket, optional parent proof and four-byte closing nonce. It checks
the strand, side references, P and d against its own node. It recomputes C
from its signed lid, checks the 23-bit target and looks for C in the ticket.
The youngest directory member must
be mature under the ticket's exact tips. All members share one period
and maturity class. The wallet verifies the actual ticket work using
the same verifier as a master. A qualifying hash must select
the strand and satisfy the target at d. A native request with one renewal
commitment takes 397 bytes by default, or 357 bytes on version 2.
The reply carries C and the 92-byte masked share. The collector checks
the signed share digest before summing.

With [paid checkpoints](../../zerosync/PAID.md), the ticket also binds
a 32-byte checkpoint ID and an eight-byte coverage count. The wallet
verifies work over those exact bytes.
It can release the share even if its node prefers a different receipt or
has no pending receipt. Nodes check the referenced proof, coverage and
payment when validating the block. A winning ticket alone guarantees
neither block acceptance nor inclusion of the renewal.

If the next master omits the batch, `refresh` discards the lid, closing
proof and any reply. Calling `close` on a new parent also expires the old
lid. The first 63 submissions and their order survive while eligible. Only
the last sender signs again. The collector repeats the closing work.
The console keeps this state in memory until
settlement, expiry or an explicit drop. Closing the sender wallet
forgets its pending lids. Batch state is lost on a console restart.
Earlier batches lack the closing proof. Start a fresh isolated chain
with the new rules.

## What the collector and the block reveal

For each pair of directory keys the two owners derive the same pad, domain
separated by directory and positions. They apply opposite signs. When all
64 contributions are present the pads cancel. A collector learns the gross
amount and both aggregate masks. Knowing all but one input value reveals
the remaining value. The full spent set is visible. Anonymity of the mapping
from sources to renewals and the privacy of the combined proofs are unproved.
Do not treat another submission for the same source as an independent trial.

The console's `work NAME [LEVEL]` setting applies to new submissions.
Level 0 is the default on open. Each sender, including the lid, signs a
zero stamp without a payment nonce search. Levels 1–10 require a SHAKE256
digest with at least `12 + LEVEL` leading zero bits before signing. These
payment rules also apply to manual groups. The four-bit level and 28-bit
counter occupy the upper half of the 64-bit period boundary field.

The lowest of the 64 signed work levels applies to the whole group.
Sender work covers expansion. A qualifying RandomX ticket is required
even at sender level zero.

Each bid is public. A distinctive fee may help observers link submissions.
The miner ranks an eligible batch by its total fee divided by the group's
serialized byte length. Surplus work gives no preference over another
eligible bid.

**Disclosure depends on an honest, independent lid sender.** Given
the first 63 masked amounts, adding them leaves the missing contribution
in the equation. The lid carries only its digest. The wallet checks
work before disclosing the missing term. This is a rule for releasing
a secret. Proof of work provides no encryption of a share already
known to someone. A collector that controls the last wallet, obtains
all 64 ordinary shares separately, or already knows the amounts can
compute the total earlier. Reward amounts are public. The last sender
must never give out an ordinary submission for the same source, and
must receive only the prefix digest before the win.

The missing sender's reply requires a round trip after discovery.
The miner can withhold the block, choose other payments or lose a race.
A reply can reveal the total before publication. Expiring or replacing
the lid cannot erase information already disclosed, including across
competing collectors. Consensus verifies binding and settlement, and
cannot prove when parties learned the total. No unconditional
confidentiality or guaranteed settlement follows.

The [batch verifier](renewal.rs) checks the stamps, links, individual
signatures, serials, ranges and [amount proofs](fail_stop/funding/compact.rs).
It also verifies the aggregate opening against both commitment systems.
The block omits the individual shares. Their digests remain signed. A bad
share can prevent assembly even though the signature on its digest is valid.
No guarantee of progress or attribution follows from these checks.

For gross amount M and total fees F, the new outputs sum to M − F. The
miner receives F in addition to the subsidy. At the minimum fee per member,
F is 64 atoms. The master debits M from the prior pool and
credits M to the new pool before accounting for issuance. At a proportional
cut, public rewards can be converted directly from the authenticated source
amount. A private credit additionally proves the quotient and the bounded
remainder of that conversion. Integer pool checks and cryptographic payment
checks have different assumptions. A passing test does not establish
unconditional inflation detection or theft resistance.

## Rollover and availability

Each new 345,600-master period starts with no mature current-period funds.
A miner can still extend the strand with one public coinbase split into
16 outputs. This works every block, even if nobody renews. The first such
reward needs 60 confirmations and a renewal receipt needs 10. Offset 1
counts as the first confirmation for each. After rollover, the reward
can fund a payment at offset 2 with 59 [side confirmations](../node/MATURITY.md)
and the receipt with nine. With only local confirmations they qualify
at offsets 61 and 11 respectively. A complete eligible ring is required.
Genesis alone starts with 60 reward-only masters. For every old input
and decoy, the same count continues across rollover. A payment with
two local confirmations and eight dependent side confirmations can
renew immediately. Miner and prover rewards need 60 in total.

One complete group occupies one payment slave. Its 64 new outputs cover
the [16-output minimum](../../README.md#rewards-and-payments). The default
network keeps 16 miner outputs and adds a prover output when a proof
earns a payment. Version 2 uses one coinbase output here. The signed
master records 64 key images.
A block carrying just this group and the coinbase has a 2 MiB minimum
weight limit to accommodate conversion proofs. Mixed blocks use the
standard dynamic limit. [Assembly](../block/packing.rs) can include any
eligible public batches committed by the ticket that fit the budget.

A quiet strand can advance while a particular owner's funds expire.
Spent sources, missing keys, late contributions, unavailable monthly
ranks or an invalid share can prevent a batch from completing. A candidate
balance carries no guarantee of renewal. Confirmation must precede expiry.
Conditional swap outputs cannot join a batch and must settle within their
funding period.

## Local verification

The [ferry tests](renewal/booking.rs) exercise reservation work, owner and role checks,
invalid manifests, and an entire signed settlement after substituting a
volunteer's output for an absent one before signing. They use a sparse
ledger view and a simulated winning digest.

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --release --locked --offline --lib ferry -- --include-ignored
```

Use the local toolchain and dependency cache. The signed tests cover the
first renewal period and the [phase wrap](../ledger/LIVE_SUPPLY.md)
with a sparse parent view and a simulated ticket digest. They sign and
check real batches and masters, including the slave body, fees, debit,
pruned record and malformed submissions. They check level-zero payments
and reject invalid closing work in both the release request and the batch.
They also replace a missed lid, reject stale replies, change the
difficulty and check that all 63
earlier signatures survive. A separate [ticket test](../ticket/monero.rs)
uses real RandomX at difficulty one with native and local synthetic
Monero inputs. One member pays an independent
wallet and 63 renew to themselves. The wrap test checks the recipient's
net receipt before and after pruning the payment slave. It checks that
eight side confirmations leave the receipt locked and a ninth allows
the recipient to spend it in the next local master. It serializes and
reloads a synthetic boundary with the 64 old records, then submits the
first master to the normal replay path. It checks the resulting balances
and requires the partial segment to remain ineligible for adoption. It
does not replay 16 months of signed masters. Other tests cover the integer
trail and reduced individual credits.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_NET_OFFLINE=true
cargo test --release --locked --offline --all-targets --all-features -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters --test-threads=2
```

The embedded digit parameters are pinned in
[`radix.bin`](fail_stop/funding/compact/radix.bin). Their generation and the
joint use of one-time keys for CLSAG, seat proofs and pairwise pads remain unaudited.
