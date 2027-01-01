# Zero-knowledge master pools

[Back to XAD](../../../README.md#zero-knowledge-master-pools) · [Live renewal rules](../RENEWALS.md)

This module checks an alternative way to account for a renewal. It
compiles with `experimental-master-pools`. The feature leaves the node,
wallet commands, block format and v15 validation rules unchanged.

## One Send

Suppose a wallet renews 250 atoms. The fee is 2. There is room for 300.

1. The wallet signs the usual renewal. The recipient gets 248 atoms.
   If the possible inputs already fit, the wallet is done. Otherwise it
   attaches a proof that the gross amount is between 3 and 300. Both
   parts travel together. The recipient and the decoys can be offline.
2. The miner checks the payments, adds the 2 atoms to its fees and signs
   the master accounting section. Only the miner and an eligible ZeroSync
   prover can earn rewards. The conservation check earns nothing.
3. Each validator subtracts the same hidden 250 from the older pool and
   adds it to the current pool. These operations use commitments, which
   let the validator do the arithmetic without opening either balance.
   Only the subsidy and an earned ZeroSync award increase total supply.

The optional range proof takes 1,041 bytes. Its upper limit takes another
8 bytes. The ordinary payment format stays the same.

## What the public can check

The [wallet and bounds](limits.rs) track the possible opening balance
and how much has moved since then. The [split calculation](splits.rs)
keeps two outputs from the same payment under one funding limit.
The [proposal](proposal.rs) checks the payment bodies and payouts.
The [accounts](accounting.rs) handle maturity, reductions and expiry.
The [signed section](master_proof.rs) binds the result to the proposal
and its parent. Restore a snapshot only with a previously trusted digest.

**Privacy.** Fees, rings, proof limits and timing remain visible. An
observer replaying the chain can sometimes deduce a hidden amount.

**Soundness.** The integer checks depend on valid limits for the real
payments and distinct funded sources. The module cannot guarantee that
link if all cryptography fails. A signed accounting section alone does
not verify proof of work, block packing or fork choice.

**Availability.** The public bound may reserve room for 300 even though
only 250 moved. A later renewal of 50 may therefore fail. A tighter
upper limit can help and also reveal more about the first amount.

The [local archive](../../../README.md#local-tests-and-research) contains
the original study, Lean proofs and comparison with a private prover
under `research/zero-knowledge-pools/`.
