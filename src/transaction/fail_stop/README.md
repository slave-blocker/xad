# Payment funding

[Back to XAD](../../../README.md) · [Payment format](../WORK.md#version-16-wire-format)

The node checks a [compact proof](funding/compact.rs) on every payment.
The proof links the outputs and fee to funded inputs. Each ordinary
input also carries a [serial](funding/serial.rs) that nodes can check
for reuse without learning which ring member supplied it.

A wallet can attach a second proof for a peer to check. The
[detached proof](FUNDING.md) shares the amount bindings, range checks
and ring selection code with the compact proof. Its bytes travel
separately from the block.

The earlier stand-alone payment ledger and its example are preserved
in the [local test archive](../../../README.md#local-tests-and-research)
under `tests/unit/transaction/fail_stop/`. Run its in-memory example with
`cargo test --release --locked --lib in_memory_book -- --nocapture`.
