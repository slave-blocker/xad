import Lean
import Lean.Replay

/-! Recheck the new modules and both pinned imports against a fresh
Std environment. Verify separation of the executable numerical functions
from witness data, and check the dependencies of the supply theorem. -/
open Lean

def closure (root : Name) (env base : Environment) : IO (Std.HashSet Name) := do
  let mut work := [root]
  let mut seen : Std.HashSet Name := {}
  while !work.isEmpty do
    let name := work.head!
    work := work.tail!
    if base.contains name || seen.contains name then continue
    seen := seen.insert name
    let some info := env.find? name
      | throw (IO.userError s!"missing dependency {name}")
    for child in info.getUsedConstantsAsSet do
      work := child :: work
  return seen

def required := [
  `Renewal.verified_execution, `Renewal.dominates, `Renewal.strict_gain,
  `Renewal.Larger.larger_examples, `Renewal.Larger.linked_layout,
  `Renewal.no_extra_data, `Renewal.no_extra_numeric_observation,
  `Renewal.ordinary_progress, `Renewal.arbitrary_extension, `Renewal.fixed_accepted,
  `Renewal.quote_exact, `Renewal.quiet_room, `Renewal.recompute, `Renewal.solo_accepted,
  `Renewal.receipts_exact, `Renewal.positive_window, `Renewal.recover_stock,
  `Renewal.Report.losses, `Renewal.Report.reduction_public, `Renewal.price_resources,
  `Renewal.pair_roundtrip, `Renewal.Fast.replay_eq, `Renewal.Fast.resume,
  `Renewal.Floor.fast_correct, `Renewal.separation_of_checks,
  `Renewal.Families.twelve, `Renewal.Families.numerical_width,
  `Renewal.Families.no_exact_total_loss, `Renewal.Families.no_exact_stock,
  `Renewal.Families.one_public_history, `Renewal.Disclosure.exact_count,
  `Renewal.Disclosure.twelve_fees, `Renewal.Rings.arbitrary_positions,
  `Renewal.Uniform.writes, `Renewal.Uniform.one_column, `Renewal.Uniform.one_reading,
  `Renewal.Uniform.one_receipt, `Renewal.Uniform.positive_limit,
  `Renewal.Uniform.fixed_envelope, `Renewal.Packing.field_cost,
  `Renewal.Fixtures.award_before_burn, `Renewal.Fixtures.wrong_reward,
  `Renewal.alone, `Renewal.personal_remainder, `Renewal.survives_fee,
  `Renewal.Serials.serial_history, `Renewal.Serials.disjoint, `Renewal.Serials.append,
  `Renewal.Offsets.one_column, `Renewal.Offsets.deduction_iff, `Renewal.Offsets.two_losses,
  `Renewal.Offsets.zero_boundary, `Renewal.Offsets.ready_iff, `Renewal.Offsets.unique,
  `Renewal.Payable.exact, `Renewal.Payable.criterion, `Renewal.Payable.small_cut,
  `Renewal.Payable.examples, `Renewal.Single.one_column, `Renewal.Single.selected, `Renewal.Stored.one_index,
  `Renewal.Ceiling.largest, `Renewal.Ceiling.collision, `Renewal.Ceiling.universal,
  `Renewal.Ceiling.all_slots, `Renewal.Ceiling.layout, `Renewal.Ceiling.admitted,
  `Renewal.Availability.first_period, `Renewal.Availability.prefix_shape,
  `Renewal.Availability.blocked_window, `Renewal.Availability.cutoff,
  `Renewal.Availability.window, `Renewal.Availability.outcomes,
  `Renewal.Availability.no_price, `Renewal.Availability.recover,
  `Renewal.Exposure.conservation, `Renewal.Exposure.same_observation,
  `Renewal.Exposure.unchanged, `Renewal.Exposure.preserve,
  `Renewal.Exposure.Extrema.min_max, `Renewal.Exposure.Example.saved,
  `Renewal.Exposure.Example.choices, `Renewal.Exposure.Example.sharp,
  `Renewal.Exposure.Hidden.hidden_pair, `Renewal.Exposure.Hidden.comparison,
  `Renewal.Exposure.still_blocked, `Renewal.Exposure.private_family,
  `Renewal.Recovery.recovered, `Renewal.Recovery.at_cut, `Renewal.Recovery.restore_at_seal,
  `Renewal.Recovery.collision,
  `Renewal.Recurring.closing_checks, `Renewal.Recurring.linked, `Renewal.Recurring.compatible,
  `Renewal.V15.pair_valid, `Renewal.V15.pair_unique, `Renewal.V15.pair_complete,
  `Renewal.V15.miner_share, `Renewal.V15.single_output, `Renewal.V15.private_close,
  `Renewal.V15.full_opening, `Renewal.V15.small_tail_reduction,
  `Renewal.V15.tail_conversion_threshold, `Renewal.V15.deduction_recovery,
  `Renewal.V15.closing_recovery, `Renewal.V15.checked_gap, `Renewal.V15.upper_bound_alone,
  `Renewal.Capacity.accept_iff, `Renewal.Capacity.additional_gate,
  `Renewal.Capacity.checked_gate, `Renewal.Capacity.period_schedule, `Renewal.Capacity.period_budget,
  `Renewal.Capacity.Roster.passes_permutation, `Renewal.Capacity.Roster.any_iff,
  `Renewal.Capacity.Roster.wallet_iff, `Renewal.Capacity.Roster.preference_loss,
  `Renewal.Capacity.picks_count, `Renewal.Capacity.Roster.distinct_draws,
  `Renewal.Capacity.Roster.winning_iff, `Renewal.Capacity.Roster.counts,
  `Renewal.Capacity.Roster.positive_count, `Renewal.Capacity.Cases.mixed_blocked,
  `Renewal.Capacity.Cases.passive_decoy, `Renewal.Capacity.Cases.conditional_examples,
  `Renewal.Capacity.Branching.history_totals, `Renewal.Capacity.Branching.history_gap,
  `Renewal.Capacity.Branching.projection_funded, `Renewal.Capacity.Branching.sheet_limits,
  `Renewal.Capacity.Branching.Tree.sharp_upper, `Renewal.Capacity.Branching.Tree.sharp_history,
  `Renewal.Capacity.Pressure.master_sum, `Renewal.Capacity.Pressure.scheduled_bound,
  `Renewal.Capacity.Pressure.early_nine, `Renewal.Capacity.Pressure.sixteen_too_many,
  `Renewal.Capacity.Pressure.thirty_two_too_many,
  `Renewal.Capacity.Rollover.paid_iff, `Renewal.Capacity.Rollover.gap_identity,
  `Renewal.Capacity.Million.family, `Renewal.Capacity.Million.prior_knowledge,
  `Renewal.Capacity.Million.known_floor, `Renewal.Capacity.Million.linked,
  `Renewal.Capacity.Million.million_after_twelve,
  `Renewal.Capacity.Outlook.remaining, `Renewal.Capacity.Outlook.future_bound,
  `Renewal.Capacity.Outlook.owner_blocked, `Renewal.Capacity.Outlook.fits_after_release,
  `Renewal.Capacity.Outlook.full_catalog_blocked, `Renewal.Capacity.Outlook.all_released,
  `Renewal.Capacity.Outlook.one_in_sixteen, `Renewal.Capacity.Outlook.delayed,
  `Renewal.Capacity.Outlook.sibling_values, `Renewal.Capacity.Outlook.first_renewal,
  `Renewal.Capacity.Outlook.hard_shortage,
  `Renewal.Reservation.ring_price, `Renewal.Reservation.solo_price,
  `Renewal.Reservation.public_identity, `Renewal.Reservation.accepted,
  `Renewal.Reservation.post_agreement, `Renewal.Reservation.prior_allowance,
  `Renewal.Reservation.price_exact, `Renewal.Reservation.conservation,
  `OrdinalSerial.transport, `OrdinalSerial.decode_seal, `OrdinalSerial.exact_lane,
  `Xad.evidence_local, `Xad.matching_gate_iff]

def main : IO Unit := do
  initSearchPath (← findSysroot)
  let base ← importModules #[{module := `Std}] {}
  let pack ← importModules #[{module := `Results}] {}
  let mut safe : Std.HashMap Name ConstantInfo := {}
  let mut excluded := 0
  for (name, info) in pack.constants do
    if !base.contains name then
      if info.isUnsafe || info.isPartial then
        excluded := excluded + 1
      else
        if let .axiomInfo _ := info then
          throw (IO.userError s!"unexpected axiom {name}")
        safe := safe.insert name info
  for name in required do
    unless safe.contains name do throw (IO.userError s!"missing theorem {name}")
  let checked ← Environment.replay safe base
  for (name, _) in safe do
    unless checked.contains name do throw (IO.userError s!"missing after replay {name}")
  let file ← IO.FS.readFile "theorems.tsv"
  let mut names : Std.HashSet Name := {}
  for line in file.splitOn "\n" do
    if line.isEmpty then continue
    let [ident,_] := line.splitOn "\t"
      | throw (IO.userError s!"bad theorem index entry {line}")
    let name := ident.toName
    if names.contains name then throw (IO.userError s!"duplicate theorem {name}")
    let some (.thmInfo _) := checked.find? name
      | throw (IO.userError s!"missing theorem after replay {name}")
    names := names.insert name
  IO.println s!"Confirmed all {names.size} indexed local theorem names after replay."
  let collect : CollectAxioms.M Unit := do
    for (name, _) in safe do CollectAxioms.collect name
  let (_, report) := (collect.run checked).run {}
  for name in report.axioms do
    unless [`propext,`Classical.choice,`Quot.sound].contains name do
      throw (IO.userError s!"unexpected logical axiom {name}")
  IO.println s!"Kernel replay passed on {safe.size} safe declarations including the reference."
  IO.println s!"Excluded {excluded} unsafe/partial compiler declarations. Checked {required.length} named results."
  IO.println s!"Transitive logical dependencies {report.axioms}"
  let forbidden := [`Xad.Coin,`Xad.State,`Xad.Pick,`Xad.Block,`Xad.Pools,`Xad.Master,
    `Xad.Payment,`Xad.Tag,`Xad.Encoding,`Xad.Lane,`Xad.Scalar.Coordinates,
    `OrdinalSerial.Frame,`OrdinalSerial.View,`OrdinalSerial.Scan,`OrdinalSerial.Admit,
    `OrdinalSerial.Cover,`Renewal.Tracks,`Renewal.Checked,`Renewal.Report,`Renewal.Branch]
  for root in [`Renewal.Exposure.replay,`Renewal.Availability.Room,`Renewal.replay,`Renewal.Fast.replay,`Renewal.expiryEstimate,
      `Renewal.reductionEstimate,`Renewal.Offer.limit,`Renewal.Offsets.ready,`Renewal.Payable.ready,`Renewal.Stored.ready,`Renewal.Stored.shift,
      `Renewal.Ceiling.quote,`Renewal.assign] do
    let used ← closure root checked base
    for name in forbidden do
      if used.contains name then throw (IO.userError s!"{root} depends on {name}")
  IO.println "Numerical execution has no reference payment, opening, selector, stock or proof-witness dependencies."
  -- The reservation machine reuses the public pool arithmetic on upper
  -- bounds. It may read its public headers, never the underlying State.
  let privateInputs := forbidden.filter (fun n => n != `Xad.Pools && n != `Xad.Master)
  for root in [`Renewal.Reservation.check,`Renewal.Reservation.post] do
    let used ← closure root checked base
    for name in privateInputs ++ [`Renewal.Reservation.Agreement,`Renewal.Reservation.Branch] do
      if used.contains name then throw (IO.userError s!"{root} depends on {name}")
  IO.println "Reservation execution uses public pool arithmetic and no private ledger or receipt witnesses."
  for root in [`Renewal.Capacity.Context.room,`Renewal.Capacity.Context.accept,
      `Renewal.Capacity.Outlook.best,`Renewal.Capacity.Pressure.quote,
      `Renewal.Capacity.Pressure.master_sum] do
    let used ← closure root checked base
    for name in privateInputs ++ [`Renewal.Capacity.Branching.Claim,`Renewal.Capacity.Roster,
        `Renewal.Capacity.Pressure.Billed,`Renewal.Capacity.Rollover.Pays] do
      if used.contains name then throw (IO.userError s!"{root} depends on {name}")
  let pressure ← closure `Renewal.Capacity.Pressure.early_nine checked base
  for name in [`Renewal.Capacity.Pressure.one_block,`Renewal.Capacity.Pressure.scheduled_bound,
      `Renewal.Capacity.period_schedule,`Renewal.Capacity.period_budget,`Renewal.V15.totals] do
    unless pressure.contains name do throw (IO.userError s!"missing period dependency {name}")
  let blocked ← closure `Renewal.Capacity.Outlook.hard_shortage checked base
  for name in [`Renewal.Capacity.Outlook.first_renewal,`Renewal.Capacity.Outlook.owner_blocked,
      `Renewal.Capacity.Outlook.future_bound,`Renewal.Capacity.Outlook.later_totals,
      `Renewal.Capacity.pending_step,`Renewal.Capacity.member_bound] do
    unless blocked.contains name do throw (IO.userError s!"missing future-room dependency {name}")
  let fixedPath ← closure `Renewal.Capacity.Million.family checked base
  for name in [`Renewal.Capacity.Million.closing_checks,`Renewal.Capacity.Rollover.paid_iff,
      `Renewal.Capacity.positive_gate,`Renewal.Reservation.Check,`Xad.Monetary] do
    unless fixedPath.contains name do throw (IO.userError s!"missing path dependency {name}")
  IO.println "Public master and room calculations exclude real-source and private-balance witnesses."
  let wallet ← closure `Renewal.Recovery.restore checked base
  for name in [`Xad.State,`Xad.Inventory,`Xad.Block,`Xad.Pick,`Xad.Master,`Xad.Pools,
      `Renewal.Reservation.Agreement,`Renewal.Recovery.Exact,`Renewal.Recovery.Tags] do
    if wallet.contains name then throw (IO.userError s!"wallet depends on {name}")
  let restored ← closure `Renewal.Recovery.restore_at_seal checked base
  for name in [`Renewal.Recovery.remove_once,`Renewal.Recovery.follow,`Renewal.Recovery.at_cut,
      `Renewal.Reservation.price_exact,`Renewal.Reservation.accepted] do
    unless restored.contains name do throw (IO.userError s!"missing recovery dependency {name}")
  IO.println "Wallet restore requires opened records, spend markers and the public price only."
  let core ← closure `Renewal.verified_execution checked base
  for name in [`Xad.evidence_local,`OrdinalSerial.exact_lane,`Xad.debit_exact,
      `Xad.read_candidate,`Renewal.population_sound,`Renewal.stable_iff,
      `Renewal.Report.install_step,`Renewal.Fast.replay_eq,`Xad.stock_identity] do
    unless core.contains name do throw (IO.userError s!"missing proof dependency {name}")
  let reserve ← closure `Renewal.Reservation.conservation checked base
  for name in [`Renewal.Reservation.post_agreement,`Renewal.Reservation.price_exact,
      `Renewal.Reservation.accepted,`Renewal.Reservation.public_identity,
      `Renewal.Report.debits_paid,`Xad.debit_exact,`Xad.stock_identity,`Xad.step_sound] do
    unless reserve.contains name do throw (IO.userError s!"missing reservation dependency {name}")
  let v15 ← closure `Renewal.V15.tail_conversion_threshold checked base
  for name in [`Renewal.V15.totals,`Renewal.V15.reduction_iff,`Renewal.V15.reward_bound,
      `Renewal.Reservation.Check,`Xad.Monetary] do
    unless v15.contains name do throw (IO.userError s!"missing v15 closing dependency {name}")
  let audit ← closure `Renewal.V15.closing_recovery checked base
  for name in [`Renewal.V15.deduction_recovery,`Renewal.V15.reduction_iff,`Xad.expiry] do
    unless audit.contains name do throw (IO.userError s!"missing audit dependency {name}")
  for name in privateInputs do
    if audit.contains name then throw (IO.userError s!"public recovery depends on {name}")
  let gap ← closure `Renewal.V15.checked_gap checked base
  for name in [`Renewal.Report.debits_paid,`Renewal.Reservation.reserve_covers,
      `Renewal.Reservation.upper] do
    unless gap.contains name do throw (IO.userError s!"missing backing dependency {name}")
  IO.println "Closing recovery uses public data. The exact gap theorem also requires checked debits."
  let recurring ← closure `Renewal.Recurring.compatible checked base
  for name in [`Renewal.Families.twelve,`Renewal.Recurring.closing_checks,
      `Renewal.Reservation.check,`Renewal.Recurring.individual] do
    unless recurring.contains name do throw (IO.userError s!"missing repeated renewal dependency {name}")
  let overlap ← closure `Renewal.Exposure.conservation checked base
  for name in [`Renewal.Exposure.release,`Renewal.Exposure.reads,`Renewal.Exposure.settle,
      `Renewal.Exposure.next_bound,`Renewal.Serials.append,`Xad.debit_exact,`Xad.stock_identity] do
    unless overlap.contains name do throw (IO.userError s!"missing overlap dependency {name}")
  IO.println "The supply proof uses checked payment equations, selection, exact debits, pricing and reference stock conservation."
