# One-message renewals from a public set of old outputs

The [experiment](directory.rs) obtains its group keys from old receipts
already in the wallet's public ledger. A wallet can make its one submission
before seeing any other renewal. It can then go offline. A collector learns
the sum and both aggregate blinding values as soon as the full set arrives.
The user accepted early disclosure and ruled out wallet replies during the
experiment. Ordinary payments within a period stay unchanged.

The cost of this construction is a **public set of fully spent outputs**.
The handover's authorization format still uses 16-member CLSAG for each
input, and every such signature and monetary proof is checked. An observer
now knows the set of old outputs consumed by each complete ring. The hidden
choice is their assignment to the 16 payments in that ring. A single missing
or already spent input can prevent the entire group from crossing the cutoff.
This is a research case with strong participation requirements.

## What goes on the wire

The fixture uses the imported original-unit proof profile. On strand 0 at
height 669,600, a checked sparse archive has 16 old months and k signed
two-output splits per month. Each split divides 1.65 XAD between two
independently generated addresses. Each possible source has at least
0.01 XAD. The deterministic directory takes the first output of each
split. For each fixed within-month split number, the 16 selected outputs,
one per month, form one ring. There are k such rings and n = 16k selected
sources. The other n outputs do not participate. Their values complement
the selected amounts. One contribution per split avoids the known full
population total in [COVERAGE.md](COVERAGE.md).

1. The wallet verifies its own old receipt and computes the directory
   locally. The directory ID covers the epoch, parameters, ordered output
   identifiers and hashes of the complete public outputs. A different
   period, strand, policy or list changes the domain. The experiment
   assumes this exact history is available to each wallet.
2. The wallet creates a self-renewal with a single input, a single output
   and a one-tick fee. The one-input unchanged-scale rule assigns the
   pseudo-output the single new output's mask. Together with the audit
   mask derived from that output and the old amount, the wallet thus
   knows its opening triple before authorization. The test checks the
   resulting triple against what the signed record actually used.
3. Use the private destination scalar of the selected old receipt and
   the public destination points of **all** other selected receipts
   to compute pairwise pads, including across rings. Every pair computes
   the same shared point by the usual key agreement identity. The pad
   domain includes the directory and both ordered source indices. Add
   the pad at the earlier index and subtract it at the later one. Send
   neither source index nor public key identifying the real position.
   The test uses newly generated synthetic accounts only. Using the
   same one-time key for CLSAG and key agreement requires a joint
   security analysis before any deployment.
4. The authorization domain binds the directory and a 32-byte digest
   of the 92-byte masked contribution. The wallet sends the contribution,
   compact signed payment and companion proof in one stamped datagram.
   The miner replaces the contribution with its digest for block storage.
   No separate enrollment, server or later response is present. The
   signature authenticates the chosen digest. It does not show that the
   submitted share is consistent with every neighbor's pad.
5. The collector reconstructs the digest, checks eligibility, payment,
   proof, lane, distinct markers and multiplicities and sums the shares.
   The resulting triple must open both aggregate commitments. This works
   before any linked work. Any other holder of the messages can do it
   at the same time. The computation reveals more than the integer to
   collectors. It discloses both aggregate blinding scalars.
6. A miner links the chosen ordering, binds the candidate in the
   eight-strand work input, finds a ticket and signs the sealed master.
   A public receiver uses the payment bodies with digests, the reward
   and the master. It independently rebuilds the batch, checks work,
   authorization, aggregate opening and integer transition. It can
   validate without collecting the original masked contributions.
   The master publishes the gross sum, audit scalar and ordinary opening
   proof. Fees and aggregate net credit follow publicly.

The imported request code encodes a lower bound of 50. The new signed
directory policy additionally requires all n chosen outputs. In this
fixture any 16 distinct valid, linkable authorizations in a single
16-element ring must use every position exactly once, assuming ordinary
authorization and linkability hold. This counting argument has no force
under failure of those assumptions. The group is predetermined by the
public inputs. A miner may choose an order and reward independently.
Allowing a miner to redefine the group would invalidate the argument.

## Old inputs only

The [source rule](periods.rs) uses the candidate height h on its own
strand. Write L = 345,600 and b = L floor((h−1)/L). If b = 0 there is
no expiry renewal. Otherwise **every member of every input ring** must
be eligible at h and belong to [b−L+1,b]. This excludes a mixed ring
and also two individually uniform rings drawn from opposite halves.
The new output belongs to the retained interval at h. No input from
there can be used to pay the fee. The one-input shape remains a further
restriction of the signed prototype.

At h = 691,200 the allowed interval is 1 through 345,600. At h = 691,201
it becomes 345,601 through 691,200. A reorganization back across that
height requires reevaluating eligibility. Source selection in the wallet
and public validation both apply the rule. The separate membership
variant applies it to its auxiliary rings as well. This code is confined
to experimental renewal processing. Production transfers are unchanged.

## Size derivation for k = 4

| Item | Bytes | Contents |
|---|---:|---|
| Signed payment | 2,391 | Includes six calendar reference bytes and 926 CLSAG bytes |
| Monetary attachment | 3,897 | One projected one-input proof |
| Compact record | 6,324 | Payment, attachment, 32-byte contribution digest, four framing bytes |
| Wallet submission | 6,390 | Payment, attachment, 92-byte masked contribution and ten stamp/framing bytes |
| Payment slaves | 404,820 | 64 compact records and seven 12-byte headers |
| Master | 4,665 | Ticket, branch, nonces, summaries, images, seal, numeric pool and signature |
| Final reward slave | 319 | One coinbase |
| Complete block | 409,804 | 6,403.1875 bytes per renewal including block overhead |

The [signed run](results/directory.log) agrees with these calculated sizes.
The signed payment is already
included in each full record. The wallet transmission and block record
are separate representations. Network packet headers, relay fanout and
storage indexes are outside these byte counts. The 144-byte seal is
shared once per block. The 3,897-byte attachment occurs once **per input
payment** in this one-input experiment. Every payment still has its own
proof and signature.

The signature length follows from two 52-byte fields and 16 full
411-bit responses packed into 822 bytes in the imported
[CLSAG bundle](../2026-12-23/xad/src/crypto/clsag/bundle.rs).
The calendar needs six bytes for 8¹⁶ possibilities. The attachment uses
[the prior schema](../2026-12-23/xad/src/transaction/fail_stop/funding/compact/trials/exact/conservation/archive/population/dense.rs)
with one scalar, 27 left and 27 right points. These occupy 3,920 bytes
before transport encoding. The packed length is
ceil((255 + 27 × (382 + 763)) / 8) = 3,897. The small proof relies on
the checked source floor, fixed fee and a single destination determined
by conservation. It cannot be extrapolated to arbitrary histories,
conversion or split payments. The imported monetary experiment uses
additional BLS12-381 objects alongside Curve41417 authorization.

The public-debit comparison is 5,420 bytes in the imported one-input
[renewal table](../2026-12-23/xad/src/transaction/fail_stop/measurements/slaves/adaptive/renew.csv).
The compact directory record costs 904 bytes more under its own source
and proof assumptions. The old private 50-payment fixture used 6,290
bytes per record with four calendar bytes. At six calendar bytes the
comparable size would be 6,292, leaving 32 extra bytes for the new
digest. That earlier verification required a test-supplied opening.

## Privacy of the ideal mask layer

Fix the directory, public ring of each payment, public order, all
coalition assignments and openings, and every pad incident to them.
For h honest slots the complete graph contains all honest pairs.
With independent uniform pads on those pairs the
[component theorem](PRIVACY.md) makes the honest shares uniform on the
tuples with the fixed residual triple sum. For h ≥ 1 there are exactly
|D|^(h−1) such tuples. Permuting assignments within each ring permutes
the fixed offsets from coalition edges among the honest post positions.
Their sum stays fixed. The same distribution therefore applies in public
post order whenever the aggregate triple is unchanged. Applying a public
deterministic tag to the shares preserves that equality of distributions.

The [small exact test](check_directory.py) uses two lanes of three and
a 16-element additive group. It enumerates each assignment consistent
with known slots for two fixed samples of coalition pads and two choices
of openings. The cases include changing the lane subtotals while holding
the full triple constant. With four honest slots, 16,777,216 pad
assignments give 4,096 equally frequent transcripts. With one honest slot
per lane, there is only one possible mapping, even though a global pad
can still hide the amount split. If only the numeric total stays equal
and a blinding sum changes, the full-share transcript sets are disjoint.
See [the six cases](results/directory-privacy.txt).

This theorem does not establish privacy of public commitments, proofs,
key images, correlated origins or traffic. In particular a public set of
16 consumed outputs can be useful side information in other rings. Even
in a single lane the number of possible assignments before further
evidence is at most h_j! if h_j slots there remain unknown. The number
of candidate sources for one post is at most h_j. Neither count implies
uniform posterior probabilities. A participant who knows all other
amounts can infer the remaining one. A sender who already knows both
amounts of a historical split can recognize that split's contribution.

## Availability, retries and accounting

The masks cancel exactly once per edge. Every wallet must provide a
correct contribution before the common deadline. If the probability
that a designated output is eligible and produces a correct timely
message is p independently for each slot, availability is p^n. This
assumption is illustrative. A lost key, a spent receipt, one refusal,
or a single inconsistent contribution can be sufficient to stall.
Broadcasting a valid solution late cannot restore an expired output.
The test does not provide a replacement policy.

Only the identical post may be retransmitted. A real wallet needs a
durable record per old input before its first transmission. A reorg
must not trigger generation of a different opening under the same pads,
or automatic consent to a new directory. A withheld or orphaned block
cannot erase an already learned total. A changed parent still requires
fresh validation and new ticket work. Other strands remain independent.

The public integer pool can reject an overdraft without cryptography.
The equations equating the total to the intended hidden amounts are
separate. No proof that all hidden receipts remain individually backed
under simultaneous cryptographic failure follows from this experiment.
It also omits a durable wallet journal, a production archive validation
path, full pruning and network behavior.
