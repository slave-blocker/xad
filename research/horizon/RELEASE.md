# What a solution-time opening would have to provide

## Interface

The disclosure moment is the first private discovery of a valid ticket
for the exact eligible payments on the chosen strand. No announcement
or confirmation is required. An earlier winner who withholds a solution
still counts. This event is defined in an execution history. A node
cannot determine the earliest private discovery from a later accepted block.

Let P include the authenticated public ledger context, the policy, the
records of spent images, and the admitted amount bounds. Let W be the
wallet messages. A miner builds an ordered list B from W with the
required links and pre-release proofs. For each of eight strands, bind
its parent, policy, selected rows, reward and ordered slave summaries.
Use an explicit empty commitment on an unused strand. A solution must
satisfy all the following relations.

1. The ticket work selects the claimed strand and meets its target.
2. The selected parent and the candidate commitment agree with the
   ticket input. Later advances on other strands are irrelevant.
3. The records decode canonically, are distinct and eligible, and contain
   valid per-payment authorization and monetary proof attachments. The
   miner cannot choose the amount bounds, rules or audit mode.
4. Any cohort consent restriction, eligibility deadline and image set
   apply to these records. The total is absent from the pre-release input.

The intended result is a numeric total S and enough evidence for the
final signed master. In the imported representation an opening for the
miner consists of S and two blinding sums, one in each scalar field.
The final master can replace the ordinary scalar with a proof bound to
the solved candidate. A different representation could instead disclose
only S and derive the proof without exposing either scalar to the miner.
The experiment does not do that.

A correct release design must specify distinct algorithms for the wallet
and miner. The wallet receives only P and its own private data. The
miner receives P, signed messages, its own state and its valid work.
It must obtain the result with small additional computation and zero
post-solution network inputs. No wallet openings may enter the miner
through a fixture. The validator takes the final bytes and public chain
state. It must check both the aggregate relation and the public integer
transition before changing spend or supply state.

## Three different times

Call the last independent submission time L, discovery D and time of
the last required conditional reply R. For a fixed pre-enrolled cohort
and readily summable shares the total is available by L. Valid candidates
require these submissions before D. For responses sent after checking
the solution, R exceeds D under positive delays and may never occur.
A solved candidate witnessed by nobody else is enough to separate these
cases. No measurement of average response latency can establish equality
with D.

If a fixed last participant rather than the miner supplies the final
missing value, it can know the result before the miner, or it must first
learn about the win. Requiring that sender to be the winning ticket
owner changes independent miner selection. A policy that calls the
receipt of the last share a win merely changes the event definition.

## A necessary feature, even for one hidden bit

Consider a family of legal histories that leave one debit either a or
a+δ for a positive δ. Hold the other debits and public side information
fixed, with both choices feasible before release. If a method conceals
the sum before discovery and then reveals the exact sum, it also
implements the following single-bit functionality for that family. The
last wallet selects one of the two debits. A collector who knows all
other debits learns the bit at the permitted event by comparing the
released total with the two possibilities. Before discovery, observing
the submissions cannot distinguish the bit beyond the stipulated leakage.

This is a necessary statement about timing. The output itself identifies
the bit afterward. Demanding that this wallet remain individually
ambiguous as well is inconsistent. Requiring at least two unknown senders
changes the premise. Finding a way to delay one bit alone would still
leave open the task of exposing only a sum across many senders.

## Conditional construction and the missing assumption

For a fixed roster, suppose an abstract sealed-message service can take
an individual masked contribution and a public rule at submission and
release the contribution locally to any holder of a valid solution
covering the entire cohort. Require that it hide unreleased messages
jointly even after other solutions, including outsider-chosen
submissions, and expose no other secrets. Require the rule to validate
membership without creating a circular hash of the ciphertext containing
the rule itself. One possibility at the specification level is for the
public rule to refer to the prior roster and its own slot. A solution
must prove inclusion of that sealed object at the slot.

Under that extra functionality the wallets could seal the signed mask
messages of mode 0, the miner could open them in the winning state and
then sum them. With ideal independent pads and a connected honest graph
this would give the opening-layer component guarantee in PRIVACY.md.
Any observer who later sees the same solution could do the same.
A verifier must still enforce all monetary equations independently.
Failure by a sender to seal the right contribution remains an availability
problem unless correct encryption is proved as part of admission.

This is a specification of missing functionality, **not an implementation**.
Plain encryption under a miner key lets that miner decrypt at submission.
A proof of correct encryption does not alter that fact. A decryption
condition for one particular nonce or miner changes the set of eligible
winners. A generic promise of secrecy only for impossible statements
does not suffice for a solvable work instance while a solution remains
unknown. Delay by elapsed work on a separate puzzle does not synchronize
with the first success among competing RandomX searches. A committee,
trusted timed server or protected execution environment would introduce
a prohibited dependency. No established primitive in the imported
implementation supplies this interface.

The extra roster assumption also remains. The reply mode computes pads
after the roster becomes known and therefore needs another wallet
message. A solution with neither a roster nor a follow-up would need a
different method of joint aggregation in addition to the release rule.
The negative claims here concern these concrete interfaces. They do
not establish nonexistence of all computational conditional disclosure.
