import Reservation

/-! The v15 specialization studies a split from one known input, the
conditions for a conversion, and the difference between public backing
and exact payments. The period statements use consecutive checked
notices on the paid network with no burns. No statement assumes a
probability distribution over wallets. -/
namespace Renewal.V15
open Xad Reservation

/-- Order matters. The first slot is the receipt under discussion.
An assignment has to leave a positive amount at the other slot. -/
def Split (gross fee x y : Nat) : Prop :=
  0 < x ∧ 0 < y ∧ gross = fee + x + y

def pair (gross fee : Nat) (i : Fin (gross - (fee + 1))) : Nat × Nat :=
  (i.val + 1, gross - fee - (i.val + 1))

theorem pair_valid {gross fee : Nat} (i : Fin (gross - (fee + 1))) :
    Split gross fee (pair gross fee i).1 (pair gross fee i).2 := by
  have := i.isLt
  simp only [Split, pair]
  omega

theorem pair_unique {gross fee : Nat} (i j : Fin (gross - (fee + 1)))
    (same : (pair gross fee i).1 = (pair gross fee j).1) : i = j := by
  apply Fin.ext
  exact Nat.add_right_cancel same

theorem pair_complete {gross fee x y : Nat} (h : Split gross fee x y) :
    ∃ i : Fin (gross - (fee + 1)), pair gross fee i = (x,y) := by
  obtain ⟨positive,change,total⟩ := h
  refine ⟨⟨x - 1, by omega⟩, ?_⟩
  simp only [pair, Prod.mk.injEq]
  omega

theorem miner_share (x : Nat) :
    (∃ y, Split 16500 1 x y) ↔ 1 ≤ x ∧ x ≤ 16498 := by
  constructor
  · rintro ⟨y,h⟩
    unfold Split at h
    omega
  · intro h
    exact ⟨16499 - x, by unfold Split; omega⟩

theorem single_output {gross fee x : Nat} (h : gross = fee + x) :
    x = gross - fee := by omega

/-- Number of masters that pay a positive checkpoint award. -/
def paid (b : Notice) := if b.extra = 0 then 0 else 1

variable {start v : Book} {b : Notice} {e miner prover imports awards : Nat}

theorem reward_bound (ok : Check v b e) : b.extra ≤ paid b * maxProver := by
  have bound : b.extra = 0 ∨ 20 ≤ b.extra ∧ b.extra ≤ maxProver := ok.2.1.2.2.1
  by_cases z : b.extra = 0
  · simp [paid,z]
  · simpa [paid,z] using (bound.resolve_left z).2

/-- Start just after a seal or at genesis. Accumulate scheduled miner
subsidies, prover awards, reservations and the count of paid awards.
The last master is checked separately so we can inspect its pre-cut value. -/
inductive Prefix (opening : Book) : Book → Nat → Nat → Nat → Nat → Prop
  | begin (empty : opening.pools.current = 0) (clear : opening.active = false) :
      Prefix opening opening 0 0 0 0
  | extend {book : Book} {m p d n : Nat} {notice : Notice} {entitlement : Nat}
      (previous : Prefix opening book m p d n)
      (ok : Check book notice entitlement) (clean : notice.burn = 0)
      (inside : ¬(header book notice).seal) :
      Prefix opening (post book notice) (m + subsidy notice.height) (p + notice.extra)
        (d + reserved book notice) (n + paid notice)

theorem totals (run : Prefix start v miner prover imports awards) :
    v.pools.current = miner + prover + imports ∧
    v.pools.prior + imports = start.pools.prior ∧
    (v.active = true ↔ 0 < imports) ∧ prover ≤ awards * maxProver := by
  induction run with
  | begin empty clear => simp [empty,clear]
  | @extend book m p d n notice entitlement _previous ok clean inside ih =>
    obtain ⟨now,old,marked,earned⟩ := ih
    have allowed : reserved book notice ≤ book.pools.prior := ok.2.1.2.2.2.2.2.1
    simp only [post,finish,if_neg inside]
    refine ⟨?_,?_,?_,?_⟩
    · change book.pools.current + reserved book notice +
        (subsidy notice.height + notice.extra) - notice.burn = _
      omega
    · change book.pools.prior - reserved book notice + _ = _
      omega
    · simp [uncertain,marked]
      omega
    · rw [Nat.add_mul]
      exact Nat.add_le_add earned (reward_bound ok)

/-- The closing rule consumes reservations through the last master.
Even one earlier reservation switches on the guard until the seal. -/
theorem reduction_iff (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal) :
    0 < reduction (header v b) ↔
      imports + reserved v b = 0 ∧
      retainedLimit < miner + subsidy b.height + (prover + b.extra) := by
  obtain ⟨now,_,marked,_⟩ := totals run
  have amount : (header v b).created = miner + subsidy b.height +
      (prover + b.extra) + (imports + reserved v b) := by
    change v.pools.current + reserved v b + (subsidy b.height + b.extra) - b.burn = _
    omega
  have guard : 0 < imports + reserved v b → (header v b).created ≤ retainedLimit := by
    intro positive
    have active : uncertain v b = true := by
      simp [uncertain,marked]
      omega
    have := ok.2.2.2.2 active
    omega
  rw [reduction, if_pos closing]
  by_cases has : 0 < imports + reserved v b
  · have := guard has
    omega
  · omega

theorem private_close (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal)
    (someImport : 0 < imports + reserved v b) : reduction (header v b) = 0 := by
  have := reduction_iff run ok clean closing
  omega

/-- Before expiry, the two public balances still fit in capacity. -/
theorem before_cut (ok : Check v b e) :
    v.pools.prior - reserved v b + (header v b).created ≤ capacity := by
  obtain ⟨height,_,_,room,carry,moved,_,_,_,credit,_⟩ := ok.2.1
  have funds := next_reward_reserved v.pools.tip
  rw [←height] at funds
  change v.pools.prior - (header v b).moved + (header v b).created ≤ capacity
  unfold Pools.stock at room
  unfold Master.issue at credit
  omega

theorem reduction_limit (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal) :
    reduction (header v b) ≤ reserve - start.pools.prior := by
  by_cases pos : 0 < reduction (header v b)
  · have none := ((reduction_iff run ok clean closing).mp pos).1
    have old := (totals run).2.1
    have bound := before_cut ok
    have cap : retainedLimit + reserve = capacity := by decide
    rw [reduction,if_pos closing]
    omega
  · omega

theorem full_opening (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal)
    (floor : reserve ≤ start.pools.prior) : reduction (header v b) = 0 := by
  have := reduction_limit run ok clean closing
  omega

theorem small_tail_reduction (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal)
    (floor : period * 6000 ≤ start.pools.prior) :
    reduction (header v b) ≤ maxProver := by
  have := reduction_limit run ok clean closing
  unfold reserve at this
  omega

/-- A necessary condition only. No claim is made that so much checkpoint
coverage is attainable on a synchronized network. -/
theorem tail_conversion_threshold (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal)
    (tail : miner + subsidy b.height = period * 6000)
    (pos : 0 < reduction (header v b)) :
    imports + reserved v b = 0 ∧ 180300887138 ≤ prover + b.extra ∧
      9317 ≤ awards + paid b := by
  obtain ⟨none,large⟩ := (reduction_iff run ok clean closing).mp pos
  have upper := Nat.add_le_add (totals run).2.2.2 (reward_bound ok)
  rw [← Nat.add_mul] at upper
  rw [tail] at large
  have limit : retainedLimit = 182374487137 := by decide
  have base : period * 6000 = 2073600000 := by decide
  have maximum : maxProver = 19353600 := by decide
  rw [maximum] at upper
  omega

/-! ## What a public total reveals -/

/-- Once a master has been checked, its carry, issuance and new total
determine its deduction from the older period. Fees do not enter the
subtraction because they change hands within the backed supply. -/
theorem deduction_recovery {p : Pools} {m : Master} (ok : Monetary p m e)
    (clean : m.burn = 0) :
    m.moved = m.created - (p.current + m.issue) ∧
      m.created = p.current + m.issue + m.moved := by
  obtain ⟨_,_,_,_,carry,_,_,_,_,balance,_⟩ := ok
  omega

/-- The closing balance alone, together with all issuance for this
period, recovers the *aggregate* amount reserved. Truncated subtraction
also works after a reduction because a reduction requires zero imports.
The opening balance additionally determines the expired backing. -/
theorem closing_recovery (run : Prefix start v miner prover imports awards)
    (ok : Check v b e) (clean : b.burn = 0) (closing : (header v b).seal) :
    let moved := imports + reserved v b
    let issued := miner + prover + b.issuance
    moved = (post v b).pools.prior - issued ∧
      expiry v.pools (header v b) + moved = start.pools.prior := by
  obtain ⟨now,old,_,_⟩ := totals run
  have enough : reserved v b ≤ v.pools.prior := ok.2.1.2.2.2.2.2.1
  have amount := (deduction_recovery ok.2.1 clean).2
  change (header v b).created = v.pools.current + b.issuance + reserved v b at amount
  have limit := reduction_iff run ok clean closing
  rw [reduction, if_pos closing] at limit
  simp only [post,finish,expiry,if_pos closing]
  change _ ∧ v.pools.prior - reserved v b + _ = _
  omega

open OrdinalSerial (Frame materialize)

/-- The public total and the private ledger can diverge even with
valid payments. The difference is precisely the old difference plus
the excess reservation for this master. This concerns the new period
before applying its seal. No extra receipt is issued for the excess. -/
theorem checked_gap {F : Type} {q : Nat} {s : State} {f : Frame F} {ss : List Sheet}
    (tr : Agreement v s) (h : Report q v.tape s f ss) :
    (header v (notice f ss)).created - (materialize s f).master.created =
      (v.pools.current - s.pools.current) + (reserved v (notice f ss) - f.batch.moved) := by
  have covered := (h.debits_paid tr.tracked).covered
  have carry := (upper tr).2
  have charge := reserve_covers h
  change v.pools.current + reserved v (notice f ss) + f.issue - total Sheet.burn ss -
    (s.pools.current + f.batch.moved + f.issue - f.batch.burn) = _
  rw [h.seen.burn]
  omega

/-- Consider only a hypothetical upper-bound test for one receipt.
Fix its real converted input and fee. Every increment up to the unused
allowance passes this weaker inequality, even though a positive one
violates exact payment balance. This is a statement about integers,
not an accepted proof or transaction. -/
theorem upper_bound_alone {gross fee allowance : Nat} (positive : fee < gross)
    (funded : gross ≤ allowance) (increment : Nat) :
    let receipt := gross - fee + increment
    (0 < receipt ∧ receipt + fee ≤ allowance ↔ increment ≤ allowance - gross) ∧
      (receipt + fee = gross ↔ increment = 0) := by
  dsimp only
  omega

end Renewal.V15
