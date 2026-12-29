# Optional conservation checks for individual payments

> Historical version 6 notes. [Version 11](../WORK.md#version-11-wire-format) transactions embed compact proofs,
> limit current payments to two inputs and two outputs, and renew old
> receipts [publicly or by ferry](../RENEWALS.md). The optional detached check
> is still available for current payments. The v11 attachment uses the
> `funding/attachment/v4` digest and proves every input and output against
> strand capacity, including reward-only rings. Earlier wire sizes, range
> shortcuts and examples of mixed-period spending apply only to the experiments below.

The recipient of an ordinary payment can later spend it with a proof.
The verifier needs the current transaction and the ledger's ring outputs.
It needs no earlier proofs. The payment's signed key images use the
same spent set as ordinary payments on the same strand.

**What a passing check establishes.** Fix the validated ledger, the
transaction bytes and the checked public parameters. The proof selects
one source per input from the actual ring. These sources are distinct.
Each determines the serial in its input. After the scheduled conversion
their independently bound values sum to exactly the new amounts plus
the fee. The signed migration subtotal also balances. These are
integer equalities. The argument allows an unbounded prover.

**What it leaves open.** Earlier transfers can have created unbacked
value. An unchecked spend can record a serial unrelated to its actual
source. A later proof cannot reconstruct that missing link. Verification
certifies neither a history back to issuance nor the whole supply. A
missing or failed check establishes neither inflation nor theft.

## Local console

| Command | Effect |
| --- | --- |
| `funding` | Show the local setting and connected peers' advertised settings. |
| `funding off` | Default. Skip the optional proofs and erase the local proof cache. |
| `funding relay` | Check and relay available proofs. |
| `funding miner` | Advertise verification as a miner. Rewards need no special treatment. |
| `pay Alice Bob 0 1000 1` | Send 1,000 atoms with a one-atom fee and no attachment. |
| `pay-funded Bob Carol 0 600 1` | Once mature, spend with an optional proof and return change. |
| `invoice Carol` | Generate a private, single-use 184-byte invoice for offline payment. Its hex can replace Carol's name. |
| `funded Carol 0` | Show unspent receipts from locally checked payments, already counted in the ordinary balance. |
| `fetch-funding PEER STRAND HEIGHT TXID` | Verify a peer's confirmed proof against a local full payment block. |

The examples assume open wallets, sufficient funds, eligible decoys and
confirmation between payments. The [wallet API](../../wallet/funding.rs)
can prepare the payment offline using a local ledger even when the node
skips proof verification. Submitting the extra through the console requires
a local relay or miner. The ordinary address path and the optional invoice
path both support one to sixteen ordinary inputs and one or two outputs.
Swaps carry the new amount binding but have no optional proof builder.

The signed 32-byte transcript nonce is a domain-separated hash of the
attachment. A peer can withhold the attachment. Substituting another
attachment would require matching the nonce and passing the independent
checks. There is no separate proof flag on an ordinary address payment.
Anyone given a private invoice can recognize its published nonce. Use a
fresh invoice each time.

## On-chain cost and compatibility

All nodes must understand development payment version 6, even in off mode.
Keep earlier histories, compact snapshots, addresses, invoices and saved
swap sessions separate. The wallet derives its new address component
from the existing spend secret. No additional key backup is needed.

* Each private output retains its two 48-byte amount points. Each
  ordinary output and public reward now also has a 48-byte debit key.
  A public reward uses the validated integer amount directly. Swaps
  keep the explicit lock identifier and their separate settlement rules.
* Each ordinary input adds a 48-byte serial and 64-byte proof of serial
  possession. Compact history retains each serial. The master continues
  to summarize CLSAG images in their original order.
* [Ring references](../references.rs) now use canonical unsigned LEB128
  height differences and indices. The 16 references cost 32 bytes for
  the first bootstrap ring, down from 192. Larger indices and height
  gaps cost more. The nonce saves another 20 bytes per transaction.
* The detached selector costs 8,352 bytes per input, or 8,832 with
  previous-period rows. Each full unsigned 64-bit range costs 19,440
  bytes. A public reward ring can use a 96-byte debit pair instead.

| Release test case | Payment bytes | Detached bytes |
| --- | ---: | ---: |
| Standard bootstrap spend, one input and one output | 3,456 | 0 |
| Full transfer of an ordinary private receipt at height 72, zero fee | 3,457–3,472 depending on decoys | 27,856 |
| Invoice and change from a bootstrap share, one atom fee | 3,917 | 21,472 |

The [network](../../network.rs) sends extras only to opted-in links with
the existing transaction dispatch. They are excluded from blocks,
consensus work, fees, public inventory and reputation. Each participating
node checks them independently. A peer's mode never changes block validity
or triggers a halt. A peer that skips proofs can still forward the base
payment. Large payments and cutoff reductions require more ranges and
can be slow. The attachment
limit is 1,200,000 bytes. Per strand, the [node](../../node/funding.rs)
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

### A unique debit for a selected ordinary output

The original Book invoice carried a masked copy of the future CLSAG
image. A sender using a reusable address cannot compute that image.
Version 6 uses a [separate serial](funding/serial.rs) for accounting.
CLSAG with 16 members remains the only spending authorization.

The address includes a public point A derived from the receiver's
spending secret. An ordinary payment creates K = A + rG, with r derived
from the one-time address offset. An invoice uses the child address and
its mask instead. G denotes the BLS12-381 G1 generator here. The receiver
derives a with K = aG and checks that equality before crediting the
output. Both K and the serial S are nonidentity subgroup points. The
serial is S = (1/a)G. Both points are in G1. The construction uses no
new amount generator.

Every ordinary spend includes S, with or without a conservation proof.
All validators reject a repeated S in the same payment, across payments
or in retained history. The [spent index](../../transaction.rs) stores
the exact 48 bytes padded to 52, with bit 414 set. A canonical Curve41417
image always has that bit clear. No digest is used for this comparison.
A Schnorr proof of control of S discourages copying a pending serial
into an unrelated payment. That check uses computational assumptions
and proves no monetary statement.

The [selector](selector.rs) exchanges the two pairing groups relative
to the Book. The determinant-one projections and product equations
are unchanged. They imply that the 16 weights sum to one and that
wᵢ(t − i) = 0 for each distinct i. Hence exactly one weight equals one.
Projecting the [linear checks](linear.rs) onto the value coordinate
gives the following equations for that same i. V and P below denote
the debit and prior pairs, and M is the two-column masking matrix.

```text
aG = Kᵢ
aS = G
V − sourceᵢ = M δ
P − (oldᵢ ? sourceᵢ : 0) = M ε       when the ring touches the old period
```

The first equation fixes a unique nonzero a, even if the output was
malformed or its creator never knew a. The second fixes a unique S.
Selecting one record twice would repeat S and fail the spent check.
The other rows fix its projected value and old-period contribution.
These implications need neither a secret logarithm nor a random
challenge. Even if two records have identical K, a passing selection
cannot spend both with different serials. A collision can strand funds.

### From field equalities to integers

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
bounding the first split output also bounds change. Each side of the
conversion equation is below 2¹²⁸, even including the remainder. The
sum of 16 unsigned debits is below 2⁶⁸. The field modulus exceeds 2²⁵⁴.
Consequently none of the integer equalities can wrap.

### Exact scope and privacy

With correct prime-order group and pairing arithmetic, strict subgroup
decoding, the verified parameters and the specified ledger records,
there is no probability term for accepting unequal projected sums.
The result holds even if H's scalar is public and the prover knows
every mask. Neither the signed attachment digest, CLSAG, the serial
possession proof nor a Fiat–Shamir challenge establishes these equations.
The node compares the exact previously checked transaction bytes before
promoting a pending receipt to confirmed status.

This is a statement about independently bound values for one payment.
The selected record is a monetary debit. The equations do not establish
that it is the actual CLSAG signer. A correctly constructed ordinary
spend consumes the same identifiers as a proved spend. With optional
checks, an arbitrary unproved spend need not link its serial to that
debit. For example, an unproved transfer could already have created a
100-atom receipt with only 60 atoms of funding. A later checked transfer
can conserve all 100. That cannot repair or certify the earlier payment.

The design is experimental and unaudited. Correct implementation, the
ledger presented to the verifier, authenticated history and delivery to
the intended recipient remain separate concerns. An unbounded observer
can recover private information. Even for a bounded observer, hiding the
link between K and S and the anonymity of the combined construction
have no formal privacy proof here. Peers carrying an attachment see
participation. Public fees, cutoff subtotals and equal-value rings
can reveal amounts. The serial and debit key add public data to every
ordinary spend and receipt, including when proof checking is off.

## Reproducing the checks

Run the release tests with the repository's two-worker settings.

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --release --locked --all-features
```

The [network test](../../node/funding/tests.rs) keeps all slave bodies
from genesis through the last tested master. It checks every payment
and miner slave against its signed master and locates the original
ordinary payment byte for byte. It checks a split and an invoice, then
spends an ordinary private receipt received with checks disabled.
It compares the serial used for both modes and passes an increased
output directly to the monetary verifier without relying on authorization.
Full slave history makes the original transaction available even when
its sender never supplied a detached proof. Separate storage tests
exercise local pruning and restoration.

The [selector tests](funding/link.rs) vary the key, serial, value and old
period independently and enumerate the projected equations in a small
field. The [serial tests](funding/serial.rs) check encoding separation
and reject a possession proof copied to another message. The tests
exercise the implementation. The general claim follows from the
equations above.
