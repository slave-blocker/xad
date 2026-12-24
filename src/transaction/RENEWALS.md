# Version 10 renewal batches

A wallet spends current funds with one or two inputs and one or two
outputs. **Only a complete renewal batch may move value from the older
16-month period.** The previous standalone tag is invalid. No miner,
swap, invoice or wallet command has a separate renewal path.

## What the wallet sends

The wallet identifies an unlocked old receipt locally. It needs a positive
amount after conversion and the chosen fee. A detached submission
contains one signed 1 → 1 payment and a masked contribution.
The CLSAG statement includes the directory ID, a digest of the share,
the fee bid and the sender's [work stamp](WORK.md).
It can be copied to competing collectors without another wallet message.
Neither the source index nor private opening should accompany it.

`Wallet::renewal_submission_to` takes the recipient's public address.
`Wallet::renewal_submission` uses the sender's own address. Both send the
converted amount minus the default one-atom fee to a single new output
on the same strand. `Wallet::renewal_submission_to_with_fee` takes an
explicit bid of at least one atom. The sender chooses the destination and
fee before signing. The recipient needs no online session or follow-up message.

Use `renew-share NAME STRAND HEIGHT INDEX [TO] [fee FEE]`. For example,
`renew-share alice 2 HEIGHT INDEX bob fee 5` sends the converted amount
less five atoms to Bob. Omit `bob` to renew to Alice. The fee can also be
written as `0.0005XAD`.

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

The console's `work NAME [LEVEL]` setting applies to new submissions.
Level 0 is the default on open and requires a zero stamp with no nonce search.
At levels 1 through 10 the wallet finds a SHAKE256 digest with at least
`12 + LEVEL` leading zero bits before signing. The four-bit level and
28-bit counter occupy the upper half of the 64-bit period boundary field.

The collector chooses a fresh seed and hashes each stamped member ID
into the previous digest in order. The seed and ordered IDs determine
the final digest. The collector performs no nonce search. All 64 signed
stamps remain verifiable in the block. The lowest member level applies
to the entire group and a miner cannot raise it. The RandomX master
ticket is independent.

Each bid is public. A distinctive fee may help observers link submissions.
The miner ranks an eligible batch by its total fee divided by the group's
serialized byte length. Surplus work gives no preference over another
eligible bid.

Anyone holding the messages can compute the total on completion, including
a collector who withholds the batch or never wins a ticket. Reorganization
cannot reverse disclosure.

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
Genesis alone starts with 60 reward-only masters. Prior-period inputs
to the batch still need 60 local confirmations for rewards and 10 for
payments.

One complete group occupies one payment slave. Its 64 new outputs already
cover the [16-output minimum](../../README.md#rewards-and-payments), so
the coinbase has one output. The signed master records 64 key images.
A block carrying just this group and the coinbase has a 2 MiB minimum
weight limit to accommodate conversion proofs. Mixed blocks use the
standard dynamic limit. [Assembly](../block/packing.rs) can include any
eligible public batches that fit without reserving any for future blocks.

A quiet strand can advance while a particular owner's funds expire.
Spent sources, missing keys, late contributions, unavailable monthly
ranks or an invalid share can prevent a batch from completing. A candidate
balance carries no guarantee of renewal. Confirmation must precede expiry.
Conditional swap outputs cannot join a batch and must settle within their
funding period.

## Local verification

Use the local toolchain and dependency cache. The signed tests cover the
first renewal period and the [phase wrap](../ledger/LIVE_SUPPLY.md)
with a sparse parent view and a simulated ticket digest. They sign and
check real batches and masters, including the slave body, fees, debit,
pruned record and malformed submissions. One member pays an independent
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
joint use of one-time keys for CLSAG and pairwise pads remain unaudited.
