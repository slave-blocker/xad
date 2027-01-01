import Lean
import Lean.Replay

/-! Reload the compiled studies, strip their imported Std dependencies,
then ask the Lean kernel to recheck the package in a fresh Std environment. -/
open Lean

def main : IO Unit := do
  initSearchPath (← findSysroot)
  let base ← importModules #[{module := `Std}] {}
  let package ← importModules #[{module := `Trials}, {module := `Ceilings},
    {module := `Precision}] {}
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
  for required in [`ZeroPools.Trials.correlated, `ZeroPools.Trials.conflict, `ZeroPools.Trials.rollover,
      `ZeroPools.diameter, `ZeroPools.tight, `ZeroPools.exact_split_decodes,
      `ZeroPools.projection_limit, `ZeroPools.certificate_iff, `ZeroPools.public_bound,
      `ZeroPools.common_price, `ZeroPools.credit_step, `ZeroPools.restart, `ZeroPools.no_overdraft,
      `ZeroPools.Groups.sharp, `ZeroPools.Groups.robust_gate, `ZeroPools.Groups.all_close,
      `ZeroPools.Groups.variation, `ZeroPools.Groups.far_from_cut,
      `ZeroPools.Groups.majorant, `ZeroPools.Groups.increments, `ZeroPools.Groups.least,
      `ZeroPools.Groups.sequential_gap, `ZeroPools.room_leak, `ZeroPools.report_and_room,
      `ZeroPools.any_gate, `ZeroPools.forced_signal, `Renewal.V15.closing_recovery,
      `ZeroPools.Constraints.signed_step, `ZeroPools.Constraints.no_extra_proof,
      `ZeroPools.Constraints.solo_bounds, `ZeroPools.Constraints.conservation,
      `ZeroPools.Constraints.four_iff, `ZeroPools.Constraints.payouts,
      `ZeroPools.Ceilings.siblings, `ZeroPools.Ceilings.largest,
      `ZeroPools.Constraints.universal_iff, `ZeroPools.Constraints.universal_money,
      `ZeroPools.Precision.minimum, `ZeroPools.Precision.attainable] do
    unless declarations.contains required do
      throw (IO.userError s!"missing {required}")
  let checked ← Environment.replay declarations base
  for (name, _) in declarations do
    unless checked.contains name do
      throw (IO.userError s!"missing after replay {name}")
  -- Check transitive declaration dependencies, including constructor types.
  for root in [`ZeroPools.audit, `ZeroPools.public_bound, `ZeroPools.credit_step,
      `ZeroPools.any_gate, `ZeroPools.forced_signal,
      `ZeroPools.Constraints.conservation, `ZeroPools.Constraints.signed_step,
      `ZeroPools.Constraints.universal_money, `ZeroPools.Ceilings.largest] do
    let mut todo := [root]
    let mut seen : Std.HashSet Name := {}
    while !todo.isEmpty do
      let name := todo.head!
      todo := todo.tail!
      if seen.contains name || base.contains name then continue
      seen := seen.insert name
      let some info := checked.find? name
        | throw (IO.userError s!"missing dependency {name}")
      for dependency in info.getUsedConstantsAsSet do
        todo := dependency :: todo
    if root == `ZeroPools.credit_step || root == `ZeroPools.Constraints.signed_step then
      unless seen.contains `Xad.evidence_local && seen.contains `Xad.debit_exact do
        throw (IO.userError "missing exact payment dependencies")
    if root == `ZeroPools.audit || root == `ZeroPools.public_bound ||
        root == `ZeroPools.Constraints.conservation ||
        root == `ZeroPools.Constraints.universal_money || root == `ZeroPools.Ceilings.largest then
      for bad in [`Xad.Evidence, `Xad.Block, `Xad.Encoding, `Xad.State, `Independent.Admit] do
        if seen.contains bad then throw (IO.userError s!"{root} uses {bad}")
    if root == `ZeroPools.any_gate || root == `ZeroPools.forced_signal then
      unless seen.contains `Renewal.Availability.histories do
        throw (IO.userError "missing paired histories")
    IO.println s!"Checked dependencies of {root}"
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
