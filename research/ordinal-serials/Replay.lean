import Lean
import Lean.Replay

/-! Replay the pinned modules and current research against Std. -/
open Lean

def main : IO Unit := do
  initSearchPath (← findSysroot)
  let base ← importModules #[{module := `Std}] {}
  let pack ← importModules #[{module := `Privacy}] {}
  let mut safe : Std.HashMap Name ConstantInfo := {}
  for (name, info) in pack.constants do
    if !base.contains name && !info.isUnsafe && !info.isPartial then
      if let .axiomInfo _ := info then
        throw (IO.userError s!"unexpected axiom {name}")
      safe := safe.insert name info
  for name in [`OrdinalSerial.transport, `OrdinalSerial.one_proof, `OrdinalSerial.exact_lane, `OrdinalSerial.scan_facts, `OrdinalSerial.close_exact,
      `OrdinalSerial.conservation, `OrdinalSerial.seal_reset, `OrdinalSerial.recurring_swap,
      `OrdinalSerial.decode_seal, `OrdinalSerial.interval_funded, `OrdinalSerial.floor_leak,
      `OrdinalSerial.independent_receipts, `OrdinalSerial.uniform_length, `OrdinalSerial.cover_exact, `OrdinalSerial.blanket,
      `OrdinalSerial.padding, `OrdinalSerial.recurring_band, `OrdinalSerial.exact_threshold, `OrdinalSerial.expiry_bounds] do
    unless safe.contains name do throw (IO.userError s!"missing {name}")
  let checked ← Environment.replay safe base
  for (name, _) in safe do
    unless checked.contains name do throw (IO.userError s!"replay missed {name}")
  let collect : CollectAxioms.M Unit := do
    for (name, _) in safe do CollectAxioms.collect name
  let (_, report) := (collect.run checked).run {}
  for name in report.axioms do
    unless [`propext,`Classical.choice,`Quot.sound].contains name do
      throw (IO.userError s!"unexpected axiom {name}")
  IO.println s!"Kernel replay passed for {safe.size} safe declarations including the reference."
  IO.println s!"Transitive logical dependencies: {report.axioms}"
