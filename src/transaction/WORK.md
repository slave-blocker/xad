# Sender work and block expansion

Every payment carries a work stamp authorized by its spender. The wallet
solves it once, before CLSAG signing. The recipient can be offline. A miner
can include the payment or leave it pending. Raising the level requires a
new signature from the spender. A valid stamp proves a qualifying result
was signed. It cannot identify the computer that searched for it or rule
out outsourcing.

The fixed transfer fee is one atom (0.0001 XAD) per signed payment at
every level. Swap funding, claims and refunds each count as a payment.
Each of the 64 renewal members pays one atom and supplies a separate stamp.
The coinbase requires no payment stamp. RandomX tickets, block rewards and
confirmation counts are independent of sender work. Expansion incurs no
extra monetary charge or reduction in subsidy.

## Choosing a level

Use `work alice` to see the current setting or `work alice 3` to select
level 3 for new transactions. Levels run from 0 to 10. Opening a wallet
resets it to 0. Existing signed payments keep their level, including
prepared swap transactions. Wallets never need to respond to a miner.

| Level | Expected trials | Multiple of base work | Ceiling at a 300,000-byte baseline |
|---:|---:|---:|---:|
| 0 | 4,096 | 1× | 300,000 bytes |
| 1 | 8,192 | 2× | 330,000 bytes |
| 2 | 16,384 | 4× | 360,000 bytes |
| 3 | 32,768 | 8× | 390,000 bytes |
| 5 | 131,072 | 32× | 450,000 bytes |
| 10 | 4,194,304 | 1,024× | 600,000 bytes |

These are geometric expectations assuming independent uniform hashes.
An individual solution can take one try. No level guarantees inclusion.
The local builder considers the reserved peer-agreement list first, then
public transactions in order of first advertised round and transaction ID.
Private stems stay out. Nodes enforce the work rules even if a different
miner chooses a different order.

## Exact validation rule

Let B be the greater of 300,000 bytes and the median of the previous
100 serialized block sizes on the same strand, using all available samples
at startup. For an even count, round the midpoint down. W is the full
encoded block length including signed master, ticket, any merged-mining
proof, repeated key images, all summaries, slave headers and coinbase.
Let T[i] be the sum of serialized transaction lengths at signed level i.
For each integer k from 0 through 10, require

```text
W − sum(T[i] for i > k) ≤ floor(B × (10 + k) / 10)
```

Also require W ≤ 32 MiB. The last inequality at k = 10 limits W to twice
B. The first charges all framing overhead and all base-level transactions
against B. Each intermediate inequality counts that same overhead plus
every transaction at or below k. This is equivalent to checking the
cumulative bytes after sorting by ascending level. The verifier uses
eleven byte totals, so reordering the same payload cannot change the
result at a fixed W. A transaction that straddles a threshold must
qualify for its last byte.

For example, with B = 300,000, a block containing 300,000 base bytes
including overhead and 25,000 level-1 bytes passes. Moving one byte from
level 1 into base bytes fails, even though W stays at 325,000. A tiny
level-10 payment cannot authorize extra level-0 payload.

The existing [renewal exception](RENEWALS.md#rollover-and-availability)
keeps a single indivisible batch eligible on a quiet strand. When a block
contains only that batch and the coinbase, W may reach 2 MiB if overhead
fits B. Every member must still pass its own work and signature checks.
Mixed blocks and larger blocks use the normal inequalities, with the
lowest signed member level applied to the entire batch. The 64 KiB slave
packing rule and its single oversized transaction exception still apply.

## Version 9 wire format

The low 32 bits of the period word carry the boundary. Its upper 32 bits
carry the stamp. The stamp is `(level << 28) | nonce`. Levels 11 through
15 are invalid. The wallet tries counters from 0 through 2²⁸ − 1 and
reports failure on exhaustion. This adds zero bytes to a current-period
payment. A combined renewal has a zero header stamp and carries 64 stamps
in member order. The collector hashes the signed member IDs into an
ordered chain with a fresh seed and records its final digest.

Use [XAD's hash function](../crypto/mod.rs), which takes 32 output bytes
from SHAKE256 after the raw prefix `XAD/dev/1` and the domain and fields,
each prefixed by its own little-endian 64-bit byte length.

```text
statement = encode(core with zero stamp) || encode(projection)
seed      = hash("sender/statement/v9", statement)
digest    = hash("sender/work/v9", seed, little_endian_u32(stamp))
```

Require at least `12 + level` leading zero bits, starting with the most
significant bit of the first digest byte. The statement includes the
strand, period anchor, inputs, outputs, embedded proofs and the current
payment tag or renewal directory. A detached proof or masked share is
bound by its digest. The CLSAG message uses the actual stamp. A lucky
digest with additional zeroes grants only the declared level.

Version 8 signed transactions and snapshots are incompatible. Start
with a fresh development chain. Locally pruned records rely on pins
created after full validation. Only full bodies permit independent
verification. This mechanism prices block admission in expected work.
It gives no bound on network traffic, attempted invalid messages, hardware
advantages, censorship or sustained growth of the rolling median.

## Reproduction

The [full-block test](../block/packing/tests.rs) funds separate wallets
on the first 90 masters and builds a candidate for height 91. It uses
real payment proofs, signatures, wire encoding and ledger validation
with a simulated ticket hash. The candidate exceeds 300,000 bytes by
at most 10%. The node rejects it at level 0 and keeps its tip. After
the last sender creates a level-1 payment, a block with the same payment
count and reward passes. The test also checks the packer's byte estimate
against the serialized candidate.

Run the focused tests from the repository root with local dependencies.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --all-features -- --include-ignored sender_work
cargo test --release --locked --offline --all-features -- compact_payments_include_their_proofs_in_slaves
cargo test --release --locked --offline --all-features -- --ignored signed_renewal_batch
```
