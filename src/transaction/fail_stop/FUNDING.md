# Optional conservation checks for individual payments

The recipient of an ordinary payment can later spend it with a proof.
The verifier needs the current transaction and the ledger's ring outputs.
It needs no earlier proofs. The payment's signed key images use the
same spent set as ordinary payments on the same strand.

**Scope.** A successful check establishes conservation of the independently
bound amounts in this payment, subject to the assumptions below. An earlier
transaction could have created an inflated amount. This check cannot
establish its provenance or certify the entire money supply. Neither a
missing proof nor a failed check establishes inflation or theft.

## Local console

| Command | Effect |
| --- | --- |
| `funding` | Show the local setting and connected peers' advertised settings. |
| `funding off` | Default. Skip the optional proofs and erase the local proof cache. |
| `funding relay` | Check and relay available proofs. |
| `funding miner` | Advertise verification as a miner. Rewards need no special treatment. |
| `pay Alice Bob 0 1000 1` | Send 1,000 atoms with a one-atom fee and no attachment. |
| `pay-funded Bob Carol 0 600 1` | Once mature, spend with an optional proof and return change. |
| `invoice Carol` | Generate a private, single-use 136-byte invoice for offline payment. Its hex can replace Carol's name. |
| `funded Carol 0` | Show unspent receipts from locally checked payments, already counted in the ordinary balance. |
| `fetch-funding PEER STRAND HEIGHT TXID` | Verify a peer's confirmed proof against a local full payment block. |

The examples assume open wallets, sufficient funds, eligible decoys and
confirmation between payments. The [wallet API](../../wallet/funding.rs)
can prepare the payment offline using a local ledger even when the node
skips proof verification. Submitting the extra through the console requires
a local relay or miner. The ordinary address path and the optional invoice
path both support one to sixteen ordinary inputs and one or two outputs.
Swaps carry the new amount binding but have no optional proof builder.

The signed transcript nonce is a domain-separated hash-to-curve of the
attachment. A peer can withhold the attachment. Substituting another
attachment would require matching the nonce and passing the independent
checks. There is no separate proof flag on an ordinary address payment.
Anyone given a private invoice can recognize its published nonce. Use a
fresh invoice each time.

## On-chain cost and compatibility

All nodes must understand development payment version 5, even in off mode.
Earlier development payment bodies, compact records containing those
payments and previous invoices are incompatible. There is no automatic
migration or retroactive claim about an earlier unbound output. Keep old
development data separate. Existing wallet master keys remain usable.

Every private output includes two compressed BLS12-381 G1 points, 96 bytes
in total. A standard delivery derives its mask from the ephemeral exchange
under a distinct domain, saving 52 encrypted bytes. The payment encodes
the scale once and uses a one-byte output count. At the original scale
a standard output grows by 36 bytes, and the payment saves three bytes on
the count. A swap still encrypts its mask for both recipients. A public
reward uses the validated integer amount directly, including fees, and
adds no bytes. The sixteen bootstrap outputs each use their public share.

| Release test case | Payment bytes | Detached bytes |
| --- | ---: | ---: |
| Standard one-input, one-output payment without proof | 3,476 | 0 |
| Full transfer of an ordinary private receipt, zero fee | 3,476 | 21,455 |
| Invoice and change from a bootstrap share, one atom fee | 3,889 | 15,071 |

The [network](../../network.rs) sends extras only to opted-in links with
the existing transaction dispatch. They are excluded from blocks,
consensus work, fees, public inventory and reputation. Each participating
node checks them independently. A peer's mode never changes block validity
or triggers a halt. A peer that skips proofs can still forward the base
payment. A full unsigned 64-bit range costs 19,440 bytes. Large payments
and cutoff reductions require more ranges and can be slow. The attachment
limit is 1,100,000 bytes. Per strand, the [node](../../node/funding.rs)
limits pending proofs to 32 and confirmed blobs to 1,024 and 48 MiB.

A confirmed check survives local body pruning in memory. Reorganizations
discard reverted checks. Expiry removes old receipts. Restart or disabling
verification clears the optional state. Reimport needs the signed payment
body and its still-retained ring outputs. A missing proof, body or expired
reference can prevent that historical check. It cannot prevent proving
a new payment from a live receipt.

## Why the check is independent of the Curve41417 amount generator

The [binding](funding.rs) uses the left column of the lab's
[checked setup](setup.rs). A locally generated 13,636-byte parameter file
is pinned and its column certificates checked on first use. The original
Curve41417 commitment, Bulletproofs+, CLSAG, integer pools and expiry
checks remain mandatory. The additional mechanism introduces no second
Curve41417 amount generator.

In exponent notation the two mask columns are (1,b) and d(1,b).
A pair (X,Y) represents exactly one scalar Y − bX. Adding any linear
combination of the two mask columns leaves it unchanged. The wallet
derives both masks from the encrypted or derived ordinary opening and
checks the pair as well as the ordinary commitment before crediting a
receipt. A malformed delivery can burn funds. The public check by itself
does not establish that the recipient can decrypt a matching opening.

The [polynomial range check](range.rs) uses the factorization identities
in the [original experiment](README.md). For limit T and offset O, the
sum of all weights is T − 2O. The selected factor encodes value v through
its next coefficient v − O. The complementary factor's next coefficient
is therefore T − O − v. Subtracting that coefficient from T − O and
negating its mask gives the same amount using the smaller G1 encoding.
The range argument applies to the bound value even if H's scalar is known.

For each input, the [ring link](funding/link.rs) checks one disjunction
over the actual 16 ledger candidates. In one branch the same secret x
must satisfy P = xG and I = x Hp(P) for the destination and actual image.
In that same branch the difference between the fresh debit pair and the
ledger amount must be a mask only. If the ring touches the previous period,
a second difference must also be a mask only, relative to that same
source for an old member and zero otherwise. The cyclic proof uses the
same 248-bit challenge in both fields and separate scalar responses.
The signing key and mask witnesses stay private. CLSAG remains the
spending authorization.

Each original debit V has an independent unsigned 64-bit range proof
unless every candidate is a public reward. This is necessary because an
ordinary ancestor may have supplied arbitrary binding points. The previous
contribution P is either V or zero. Without a reduction, its migrated value
Q equals P. When the retained ratio is K/B, independent bounds on Q and
the remainder R plus K P = B Q + R and 0 ≤ R < B establish exact floor
division. The verifier checks the following two differences are mask only.

```text
sum(V − P + Q) − sum(new amounts) − fee
sum(Q) − signed migration
```

Every new value has an independent range except where the equations
already bound it. A single zero-fee transfer inherits its input range.
A single input from equal bootstrap shares fixes the entire budget, so
bounding the first split output also bounds change. All sums and products
fit well below the scalar modulus, making these integer equalities.

The algebraic projection does not depend on secrecy of the scalar of H.
The complete claim assumes correct group and pairing arithmetic, validated
ledger data, canonical subgroup encoding, a sound Fiat–Shamir ring link,
binding transcript hashes and reliable key-image authorization. The
cross-group composition is experimental and unaudited. It is not an
unconditional proof under simultaneous cryptographic failure. A proof
does not certify earlier transactions, protect against stolen keys or
establish anonymity. Network observers can see participation on links
that carry the extra. Public fees, cutoff subtotals and equal-value rings
can reveal amounts even when the delivery is encrypted.
