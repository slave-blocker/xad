import Lean
import Lean.Replay

/-! Reload the compiled Examples module, strip its imported Std dependencies,
then ask the Lean kernel to recheck the package in a fresh Std environment. -/
open Lean

def main : IO Unit := do
  initSearchPath (← findSysroot)
  let base ← importModules #[{module := `Std}] {}
  let package ← importModules #[{module := `Examples}] {}
  let mut declarations : Std.HashMap Name ConstantInfo := {}
  let mut theorems := 0
  let mut generated := 0
  for (name, info) in package.constants do
    if !base.contains name then
      if info.isUnsafe || info.isPartial then
        generated := generated + 1
      else
        if let .axiomInfo _ := info then
          throw (IO.userError s!"unexpected logical axiom {name}")
        if let .thmInfo _ := info then
          theorems := theorems + 1
        declarations := declarations.insert name info
  for required in [`Independent.from_genesis, `Independent.calendar_cap,
      `Independent.supply, `Independent.format_iff, `Independent.audit_suffix,
      `Independent.recover_balances, `Independent.logAuditor,
      `Independent.Examples.cap_can_fail, `Independent.Examples.history_matters,
      `Independent.Examples.no_stock_only_pricing, `Independent.Examples.hidden_excess,
      `Xad.evidence_local, `Xad.read_candidate, `Xad.Scalar.serial_unique] do
    unless declarations.contains required do
      throw (IO.userError s!"missing {required}")
  let checked ← Environment.replay declarations base
  for (name, _) in declarations do
    unless checked.contains name do
      throw (IO.userError s!"missing after replay {name}")
  -- Check transitive declaration dependencies, including constructor types.
  for root in [`Independent.from_genesis, `Independent.calendar_cap] do
    let mut todo := [root]
    let mut seen : Std.HashSet Name := {}
    while !todo.isEmpty do
      let name := todo.head!
      todo := todo.tail!
      if seen.contains name || base.contains name then continue
      seen := seen.insert name
      if [`Xad.Pools, `Xad.Master, `Xad.State, `Xad.Monetary, `Xad.Accepted,
          `Xad.Verified, `Xad.Sound, `Independent.Window, `Independent.Room,
          `Independent.Audit, `Independent.Reduced].contains name then
        throw (IO.userError s!"{root} depends on {name}")
      let some info := checked.find? name
        | throw (IO.userError s!"missing dependency {name}")
      for dependency in info.getUsedConstantsAsSet do
        todo := dependency :: todo
    unless seen.contains `Xad.evidence_local && seen.contains `Xad.debit_exact do
      throw (IO.userError s!"{root} missing payment dependencies")
    IO.println s!"{root} uses payment evidence and exact debits, no public pool dependency."
  let dependencies : CollectAxioms.M Unit := do
    for (name, _) in declarations do
      CollectAxioms.collect name
  let (_, report) := (dependencies.run checked).run {}
  for name in report.axioms do
    unless [`propext, `Classical.choice, `Quot.sound].contains name do
      throw (IO.userError s!"unapproved logical dependency {name}")
  IO.println s!"Kernel replay passed for {declarations.size} safe declarations."
  IO.println s!"These include {theorems} theorem declarations, counting generated lemmas."
  IO.println s!"Excluded {generated} compiler-generated unsafe or partial declarations."
  IO.println s!"All logical dependencies are standard Lean axioms {report.axioms}."
