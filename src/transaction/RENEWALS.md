# Version 8 renewal batches

A wallet spends current funds with one or two inputs and one or two
outputs. **Only a complete renewal batch may move value from the older
16-month period.** The previous standalone tag is invalid. No miner,
swap, invoice or wallet command has a separate renewal path.

## What the wallet sends

The wallet identifies an unlocked old receipt locally. It needs a positive
amount after conversion and the one-atom fee. A detached submission
contains one signed 1 → 1 payment, a masked contribution and a work nonce.
The CLSAG statement includes the directory ID and a digest of the share.
It can be copied to competing collectors without another wallet message.
Neither the source index nor private opening should accompany it.

`Wallet::renewal_submission_to` takes the recipient's public address.
`Wallet::renewal_submission` uses the sender's own address. Both send the
converted amount minus one atom to a single new output on the same strand.
The sender chooses the destination before signing. The recipient needs no
online session or follow-up message. The wire format and proofs are identical
for both cases.

The wallet ranks old outputs by height and index within each month. Public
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

## What the collector and the block reveal

For each pair of directory keys the two owners derive the same pad, domain
separated by directory and positions. They apply opposite signs. When all
64 contributions are present the pads cancel. A collector learns the gross
amount and both aggregate masks. Knowing all but one input value reveals
the remaining value. The full spent set is visible. Anonymity of the mapping
from sources to renewals and the privacy of the combined proofs are unproved.
Do not treat another submission for the same source as an independent trial.

Each wallet stamp and each link in the collector's ordering requires a hash
with a zero first byte. The collector chooses a fresh starting seed. These
are small local work checks. The RandomX master ticket is independent.
Anyone holding the messages can compute the total on completion, including
a collector who withholds the batch or never wins a ticket. Reorganization
cannot reverse disclosure.

The [batch verifier](renewal.rs) checks the stamps, links, individual
signatures, serials, ranges and [amount proofs](fail_stop/funding/compact.rs).
It also verifies the aggregate opening against both commitment systems.
The block omits the individual shares. Their digests remain signed. A bad
share can prevent assembly even though the signature on its digest is valid.
No guarantee of progress or attribution follows from these checks.

For gross amount M, the new output amounts sum to M − 64 atoms. Fees add
64 atoms to the miner reward. The master debits M from the prior pool and
credits M to the new pool before accounting for issuance. At a proportional
cut, public rewards can be converted directly from the authenticated source
amount. A private credit additionally proves the quotient and the bounded
remainder of that conversion. Integer pool checks and cryptographic payment
checks have different assumptions. A passing test does not establish
unconditional inflation detection or theft resistance.

## Rollover and availability

One complete group occupies one payment slave. Its 64 separately authorized
payments satisfy the minimum of 16. Each such slave contributes 64 images
to the master. A block carrying just this group and the coinbase has a
2 MiB minimum weight limit to accommodate conversion proofs. The standard
dynamic limit still applies to mixed blocks. No additional reward is created.

For the first ten heights of a new period there are no mature current
outputs. At least one complete batch is needed at **each** of those heights.
Spent sources, missing keys, late contributions, unavailable monthly ranks
or an invalid share can prevent a group from completing. If no other
complete batch is available, the strand can stall. A candidate balance is
neither a reservation nor a guaranteed renewal. Confirmation must precede
expiry. Conditional swap outputs cannot join a batch and must settle within
their funding period.

### Keeping batches available

The first such interval begins at block 345,601 on each strand. It recurs
every 345,600 masters. At offsets 1 through 10, even the earliest new
payment is younger than the ten-block spend age. Rewards take 60 blocks
to mature. The only legal source of payments at these offsets is a
complete renewal batch. Thus the ten blocks require at least ten groups
with 640 distinct old spends. They need no particular number of wallets.

For local [assembly](../block/packing.rs), let B be the number of these
blocks still to mine, including the next block. Let P count public,
validated groups that each fit alone in the current template. Private
stems and incomplete submissions contribute zero. Both the priority pass
and fee pass share a limit of `max(1, P − (B − 1))` batches when B is
positive. With ten blocks left and eleven public groups, a miner can use
two now if they fit together. With three groups, it uses at most one now.
The miner never waits for all ten groups before mining the first one.

Assuming unchanged eligibility, adequate space, disjoint inputs and no
new arrivals, the policy covers `min(P, B)` mandatory blocks. For P ≥ B
it leaves at least B − 1 groups after the first block. For 0 < P < B it
uses just one, leaving P − 1. Repeat that argument for each later block.
The count in `template STRAND` uses the native block budget. Merge-mining
proofs, rechecks, other miners and reorganizations can change availability.
Peers still accept any otherwise valid block with multiple batches.

### What happens with no renewals

If P is zero, a miner cannot meet the payment minimum by sending funds
to itself. A clock timeout cannot mature a coin, because maturity counts
confirmed blocks. A miner also cannot establish that every other node's
mempool is empty.

Waiving the minimum for just ten blocks would move the stall to block 11
of a quiet period. With only one new reward output per block and no other
payments, the first 16 mature rewards appear at offset 76. Spending all
16 then leaves only one newly mature reward at offset 77. The 16 new
payments would be locked until offset 86.

For an illustrative count, suppose a single miner owns every reward,
makes no payments until offset T, then sends 16 zero-fee 1 → 1 payments
to itself every block. In the first ten paying blocks the miner needs
160 different inputs. At offset T + 9 only T + 9 − 60 rewards have
matured. Hence T must be at least 211. At that offset the miner starts
with 151 mature rewards, receives nine more over the next nine blocks,
then recovers 16 payments each block. This counts inputs only. Different
miners may own the rewards, and the count establishes neither ring
availability nor block validity. Version 8 does not grant this exemption.

Guaranteed progress with no spenders would require a rule allowing a
miner to extend the chain without any payment authorizations. That would
change the 16-payment rule and the [minimum opening](../ledger/LIVE_SUPPLY.md#how-much-prior-backing-was-necessary)
used in supply checks and snapshot validation. Version 8 retains both.

## Local verification

Use the local toolchain and dependency cache. The signed tests cover the
first renewal period and the [phase wrap](../ledger/LIVE_SUPPLY.md)
with a sparse parent view and a simulated ticket digest. They sign and
check real batches and masters, including the slave body, fees, debit,
pruned record and malformed submissions. One member pays an independent
wallet and 63 renew to themselves. The wrap test checks the recipient's
net receipt before and after pruning the payment slave. It serializes and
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
joint use of one-time keys for CLSAG and pairwise pads remain unaudited.
