import Capacity.Draws

/-! Arithmetic fixtures. The two maturity cases mirror constrained_parent
in src/transaction/renewal.rs. The catalog below is a separate example. -/
namespace Renewal.Capacity.Cases
open Xad

def mature (closing : Bool) : Nat :=
  (period - (if closing then 0 else 59)) * 6000 + 40000

def sparse (closing : Bool) : Context :=
  ⟨period*6000 + 40000, (if closing then 0 else 59)*6000, some (mature closing),
   (if closing then period-1 else 0)*6000,
   3*period + (if closing then period else 1),0,false⟩

theorem sparse_room (closing : Bool) :
    (sparse closing).room = mature closing ∧ 200 ≤ mature closing ∧
    (sparse closing).room - (mature closing - 150) = 150 := by
  cases closing <;> decide

theorem passive_decoy (closing : Bool) :
    let c := sparse closing
    let used := mature closing - 150
    c.fits 120 ∧ c.fits 200 ∧ c.fits (used+120) ∧ ¬c.fits (used+200) := by
  dsimp only
  rw [positive_gate (by decide : 0 < 120),positive_gate (by decide : 0 < 200),
    additional_gate (by decide : 0 < 120),additional_gate (by decide : 0 < 200)]
  have := sparse_room closing
  omega

/-- 15 preferred decoys, with the last one too expensive. The fallback
category contains a single affordable reward. Slot 15 is the owner. -/
def mixed : Roster :=
  ⟨0,(List.range 17).map (fun i =>
    ⟨i,if i = 16 then .exact 120 else ⟨1,if i = 14 then 200 else 120⟩⟩),
    15,List.range 15,[16],17,2⟩

theorem mixed_valid : mixed.Valid := by
  refine ⟨by decide,List.all_eq_true.mp ?_,by decide,by decide⟩
  decide

theorem mixed_support :
    mixed.safe 150 mixed.real = true ∧
    (mixed.same.filter (mixed.safe 150)).length = 14 ∧
    (mixed.other.filter (mixed.safe 150)).length = 1 ∧
    mixed.first = 15 ∧ mixed.denominator = 1 := by decide

theorem mixed_blocked {c : Context} {used : Nat} (room : c.room - used = 150) :
    mixed.anyRing c used ∧ ¬mixed.walletRing c used ∧ mixed.numerator (c.room - used) = 0 := by
  obtain ⟨real,a,b,k,_⟩ := mixed_support
  rw [Roster.any_iff mixed_valid,Roster.wallet_iff mixed_valid,room,
    Roster.numerator,if_pos real,a,b,k]
  decide

/-- Per thousand draws, rounded half up. Used only with a positive
denominator. Excludes an owner whose own limit exceeds the budget. -/
def missed (n bad : Nat) :=
  let all := choose n 15
  let pass := choose (n-bad) 15
  ((all-pass)*1000 + all/2)/all

theorem conditional_examples :
    0 < choose 1000 15 ∧ missed 1000 0 = 0 ∧ missed 1000 10 = 141 ∧
    missed 1000 50 = 539 := by decide

end Renewal.Capacity.Cases
