# Horizon research log

All experiments below run in the current repository, offline. They use
the imported 23 December checkout as a read-only source. None of the
test formats are accepted or broadcast by XAD. The 2,000,000-token
budget is a ceiling. It does not set a security parameter.

## 23 December 2026

1. Read the local project instructions, transfer handover, old-only
   authorization, queue, masks, knowledge-work, private replay, archival
   proof limits, public cost tables, signed run log and current ticket
   implementation. The import matched the recorded working tree. The
   imported test passed an inventory opening separately. Work alone
   reached the missing-opening condition. It selected a strand before
   assembling the payment list.
2. Added an experimental eight-branch work commitment and per-row
   link work, two release timings, a checked aggregate opening, complete
   body and master assembly and independent integer accounting. The
   first build was interrupted. The next stopped on a temporary reference
   lifetime in the pad stream. Binding the field array for the whole
   stream lifetime corrected compilation. Four targeted tests passed.
3. Two runs with actual signed payments reached settlement at 50
   payments per timing. The first run with the scale fixture was
   interrupted before the signed run finished. A repeat with the
   corresponding compiled binary completed all seven tests. Saved
   [the log](results/run.log) and [reconciled costs](results/costs.csv).
   No timings from the interrupted run are considered measurements.
4. Added finite checks for the privacy bounds, removal of graph
   vertices and repeated outputs, plus a separate [consent state
   model](consent.rs). All four state tests passed. Roster reuse
   requires durable current state. Application storage that can be
   rolled back is an explicit limitation.
5. The first two modes are used in a separate full signed run across
   the five sizes with 1,024 eligible receipts. It began with the
   seven-test version of the harness. It precomputes the simulated
   early replies after collecting records, and checks payment and ticket
   objects in the same process. Its block format agrees with the later
   receiver experiment. Treat any progress lines as incomplete until
   the corresponding test finishes.
6. Revised the experiment to send early shares as a fixed-size suffix,
   bind the locally verified ticket to its candidate through a borrowed
   permit and reconstruct a proposal with no access to the first
   collector's private state. A third timing uses cached signed replies
   for another miner who solves for the identical ordered payments.
   [The schedule model](RETRY.md) distinguishes private pooling, public
   availability, ticket readiness and announcement.
7. Documented the exact-output limits and the independent-work argument
   in [PRIVACY.md](PRIVACY.md). [RELEASE.md](RELEASE.md) separates
   necessary timing functionality from what the implementations actually
   do. [COVERAGE.md](COVERAGE.md) derives the count-only interval for a
   source population made of complementary pairs.
