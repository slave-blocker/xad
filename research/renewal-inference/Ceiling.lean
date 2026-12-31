import Stored

/-! Exact common gross ceiling for one public subtraction, uniformly
over all ordered slot intervals. No eligibility or privacy is inferred
from the existence of this ceiling. -/
namespace Renewal.Ceiling
open Xad Offsets

/-- At this gross price two consecutive original amounts first have
different positive losses but the same adjusted price. -/
def boundary (g : Nat) := retainedLimit / (g-retainedLimit)

def limit (g : Nat) := if g ≤ retainedLimit then capacity else boundary g - 1

theorem bounds {g : Nat} (high : retainedLimit < g) (cap : g ≤ capacity) :
    87 ≤ boundary g ∧ boundary g + 2 ≤ capacity := by
  have pos : 0 < g-retainedLimit := by omega
  have above := Nat.div_le_self retainedLimit (g-retainedLimit)
  unfold boundary
  constructor
  · apply (Nat.le_div_iff_mul_le pos).mpr
    have le := Nat.mul_le_mul_left 87 (Nat.sub_le_sub_right cap retainedLimit)
    exact Nat.le_trans le (by decide)
  · have size : retainedLimit+2 ≤ capacity := by decide
    omega

theorem collision {g : Nat} (cut : retainedLimit < g) :
    cutAmount g (boundary g+1) = boundary g ∧
    cutAmount g (boundary g+2) = boundary g := by
  have first : cutAmount g (boundary g+1) = boundary g :=
    (exactly_one cut _).mpr (Nat.div_mul_le_self _ _)
  have change := (Nat.div_lt_iff_lt_mul (by omega : 0 < g-retainedLimit)).mp
    (show retainedLimit/(g-retainedLimit) < boundary g+1 from Nat.lt_succ_self _)
  have second := mt (exactly_one cut (boundary g+1)).mp (Nat.not_le.mpr change)
  have high := lower_rate cut (show 0 < boundary g+2 by omega)
  have low := cut_mono (Nat.le_succ (boundary g+1)) g
  change cutAmount g (boundary g+2) ≠ boundary g+1 at second
  change cutAmount g (boundary g+1) ≤ cutAmount g (boundary g+2) at low
  exact ⟨first,by omega⟩

theorem any_interval {g fee top : Nat} {b : Range}
    (ordered : b.lo ≤ b.hi) (small : b.hi ≤ capacity) (covered : top ≤ limit g) :
    Payable.test g fee top b = true := by
  apply (Payable.criterion ordered small).mpr
  by_cases cut : retainedLimit < g
  · refine ⟨1,?_⟩
    intro x _ positive upper
    rw [limit,if_neg (Nat.not_le.mpr cut)] at covered
    have price := (collision cut).1
    have le : x ≤ boundary g+1 := by
      apply Classical.byContradiction; intro tooBig
      have := cut_mono (Nat.le_of_not_ge tooBig) g
      omega
    have step := one_lost cut le (by
      rw [Nat.add_sub_cancel]
      exact Nat.div_mul_le_self _ _)
    have := OrdinalSerial.cut_subset g x
    unfold loss
    omega
  · refine ⟨0,?_⟩
    intro x _ _ _
    simp [loss,cutAmount,Nat.le_of_not_lt cut]

/-- Sharp for all bands at any fee below the first duplicate price.
A particular ring may of course permit much more. -/
theorem largest {g fee top : Nat} (cut : retainedLimit < g) (cap : g ≤ capacity)
    (low : fee < boundary g) :
    (∀ b : Range, b.lo ≤ b.hi → b.hi ≤ capacity → Payable.test g fee top b = true) ↔
    top ≤ limit g := by
  refine ⟨?_,fun h _ ord small => any_interval ord small h⟩
  intro valid
  rw [limit,if_neg (Nat.not_le.mpr cut)]
  apply Classical.byContradiction; intro more
  have upto : boundary g ≤ top := by omega
  have pass := valid ⟨0,capacity⟩ (Nat.zero_le _) (Nat.le_refl _)
  obtain ⟨_,same⟩ := (Payable.criterion (b := ⟨0,capacity⟩) (Nat.zero_le _) (Nat.le_refl _)).mp pass
  have size := (bounds cut cap).2
  obtain ⟨a,b⟩ := collision cut
  have one := same (boundary g+1) ⟨Nat.zero_le _,Nat.le_trans (Nat.le_succ _) size⟩
    (a.symm ▸ low) (a.symm ▸ upto)
  have two := same (boundary g+2) ⟨Nat.zero_le _,size⟩ (b.symm ▸ low) (b.symm ▸ upto)
  unfold loss at one two
  omega

theorem universal {g : Nat} (cap : g ≤ capacity) :
    86 ≤ limit g ∧ limit g ≤ capacity := by
  by_cases early : g ≤ retainedLimit
  · rw [limit,if_pos early]; decide
  have wide := bounds (Nat.lt_of_not_ge early) cap
  rw [limit,if_neg early]
  omega

theorem examples :
    limit (retainedLimit + 1) = 182374487136 ∧
    limit (retainedLimit + 11052329) = 16500 ∧
    limit (retainedLimit + 11052330) = 16499 ∧ limit capacity = 86 ∧
    cutAmount capacity 88 = 87 ∧ cutAmount capacity 89 = 87 := by decide

/-- Optional conservative cap for a single renewal. The allowance
is fixed in public context prior to the payment. -/
def quote (v : Tape) (g allowance : Nat) := min (room v - allowance) (limit g)

theorem all_slots {v : Tape} {g fee allowance : Nat} {t : Table} {slots : List Nat}
    (count : slots.length = 16) (small : Small capacity t)
    (present : ∀ i ∈ slots, (lookup i t).lo ≤ (lookup i t).hi) :
    Payable.ready g fee (quote v g allowance) t slots = true := by
  simp only [Payable.ready,count,beq_self_eq_true,Bool.true_and,List.all_eq_true]
  intro i hi
  exact any_interval (present i hi) (small.lookup i) (Nat.min_le_right _ _)

/-- The two-atom fee leaves at least 84 possible receipt values if
there is room for 86 gross. No padding or particular slot is needed.
This guarantee is about the schedule, not the contents of the ring. -/
theorem layout {v : Tape} {g allowance : Nat} (cap : g ≤ capacity)
    (space : allowance+86 ≤ room v) :
    let n := quote v g allowance - 2
    84 ≤ n ∧ Uniform.Mode 2 n (some (quote v g allowance)) ∧
    Uniform.actual n false = 8728 ∧
    ∀ x, (0 < x ∧ Classic.Encodes (Uniform.schedule n) (x-1)) ↔
      0 < x ∧ x+2 ≤ quote v g allowance := by
  have limits := universal cap
  have high : quote v g allowance ≤ capacity := Nat.le_trans (Nat.min_le_right _ _) limits.2
  have low : 86 ≤ quote v g allowance := by unfold quote; omega
  have wide : 73 ≤ quote v g allowance - 2 := by omega
  dsimp only
  refine ⟨by omega,.inr ⟨congrArg some (by omega),by omega⟩,
    (Uniform.fixed_envelope (by omega) false).2 wide,?_⟩
  intro x
  rw [Uniform.schedule,if_neg (Nat.not_lt.mpr wide)]
  exact Uniform.one_column (by omega) high

/-- Subject to all the non-budget checks, the common ceiling also
passes the next master's forward accounting bound. -/
theorem admitted {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q : Nat} {m : Encoding F q} {v : Tape} {s : State}
    {f : OrdinalSerial.Frame F} {ss p e} {a : RenewalInput} {g allowance : Nat}
    (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (schedule : Scheduled v f e) (award : f.award ≤ allowance)
    (solo : members ss = [a]) (price : a.offer = some (quote v g allowance))
    (fits : a.fee + 1 ≤ quote v g allowance) :
    Audit p v (notice f ss) e := by
  apply room_suffices hq tr h schedule
  have amount := capped_high (t := v.prior.table) price
  have le : quote v g allowance ≤ room v - allowance := Nat.min_le_left _ _
  have paid : 0 < room v := by omega
  have safe := (quote_exact paid).mp (Nat.le_refl _) ((a.gross v.prior.table).hi + f.award)
    (by omega)
  simp only [byRows,Range.flow,Range.add,member_total,notice,solo,sumInputs,Range.exact,
    Notice.issuance,schedule.height]
  unfold base at safe
  omega

end Renewal.Ceiling
