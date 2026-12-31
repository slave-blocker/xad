import Lean
import Lean.Replay

/-! Reload the compiled Xad module, strip its imported Std dependencies,
then ask the Lean kernel to recheck the package in a fresh Std environment. -/
open Lean

def main : IO Unit := do
  initSearchPath (← findSysroot)
  let base ← importModules #[{module := `Std}] {}
  let package ← importModules #[{module := `Xad}] {}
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
  for required in [`Xad.conservation, `Xad.Examples.reachable_separation,
      `Xad.Examples.instant_detection_impossible, `Xad.Examples.independent_rejection,
      `Xad.Examples.independent_flow_rejection, `Xad.funding_gate_iff,
      `Xad.Examples.unbound_counterexample, `Xad.Scalar.serial_unique,
      `Xad.one_atom_then_continue, `Xad.any_length,
      `Xad.Poly.split_factors, `Xad.Classic.exact_interval, `Xad.Classic.centered_table] do
    unless declarations.contains required do
      throw (IO.userError s!"missing {required}")
  let checked ← Environment.replay declarations base
  for (name, _) in declarations do
    unless checked.contains name do
      throw (IO.userError s!"missing after replay {name}")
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
