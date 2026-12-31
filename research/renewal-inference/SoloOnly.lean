import Limits
import Column

/-! Isolate the ordinary and single-renewal part of the inherited model.
Also derive the conversion remainder from the public pricing denominator
and the wallet's own original receipt. -/
namespace Renewal
open Xad

def soloSheet : Sheet → Bool
  | .standard .. => true
  | .cross xs => decide (xs.length = 1)

def soloLog (log : List (Notice × Nat)) :=
  log.all fun entry => entry.1.sheets.all soloSheet

theorem solo_example (n) : soloLog (Families.logAt n) = true := by
  apply List.all_eq_true.mpr
  intro entry mem
  have shape := (Families.profile n).2.2 entry mem
  rcases shape.2 with empty | standard | ⟨k,one⟩
  · rw [empty]; rfl
  · rw [standard]; rfl
  · rw [one]; rfl

theorem alone {q : Nat} (hq : 2^254 ≤ q) :
    ∃ log v, soloLog log = true ∧ total Families.count log = 12 ∧
      (∀ a ∈ log, a.1.sheets.all Sheet.unquoted = true) ∧
      Fast.replay .strict (Fast.compact start) log = some (Fast.compact v) ∧
      ∀ x, 25 ≤ x → x ≤ 16498 → ∃ xs s,
        Families.Realized q log xs v s ∧ Matched q xs s ∧ Accurate s (Xad.history xs) ∧
        s.pools.stock = 2073600000 + (x-22) ∧
        Families.coin 12 0 (x-24) ∈ s.prior.left ∧
        (Families.coin 12 0 (x-24)).tag ∉ s.marks := by
  obtain ⟨_,count,shape,v,good,all⟩ := Families.twelve hq
  exact ⟨Families.logAt 12,v,solo_example 12,count,fun a ha => (shape a ha).1,
    Families.replay_both good,all⟩

/-- An accepted seal with a reduction always uses the same public
denominator for the next renewal's conversion. The wallet can construct
its exact remainder without learning the hidden actual total. -/
theorem personal_remainder {p : Policy} {g : Range} {t : Table} {r : Record}
    {x actual : Nat} (rule : Allowed p g t true 0) (mem : r ∈ t) (amount : r.span.Has x)
    (value : g.Has actual) (positive : retainedLimit < g.hi) (cap : g.hi ≤ capacity) :
    let rem := x*retainedLimit % g.hi
    rem < g.hi ∧ x*retainedLimit = cutAmount actual x * g.hi + rem ∧
    Classic.Encodes (Uniform.schedule g.hi) rem ∧
    (∀ y z, z < g.hi → x*retainedLimit = y*g.hi + z → y = cutAmount actual x ∧ z = rem) := by
  have pos : 0 < g.hi := by omega
  have same := stable_price rule value mem amount
  have fixed : cutAmount g.hi x = x*retainedLimit/g.hi := by simp [cutAmount,Nat.not_le.mpr positive]
  rw [fixed] at same
  have size := Nat.mod_lt (x*retainedLimit) pos
  have repr := Nat.div_add_mod (x*retainedLimit) g.hi
  rw [Nat.mul_comm g.hi] at repr
  dsimp only
  refine ⟨size,by rw [same]; exact repr.symm,?_,?_⟩
  · have large : 73 ≤ g.hi :=
      Nat.le_trans (by decide : 73 ≤ retainedLimit) (Nat.le_of_lt positive)
    rw [Uniform.schedule,if_neg (Nat.not_lt.mpr large)]
    exact (Uniform.represents large cap).mpr size
  · intro y z smaller eq
    have div : x*retainedLimit/g.hi = y := by
      apply Nat.div_eq_of_lt_le
      · omega
      · rw [Nat.succ_mul]; omega
    rw [div] at same repr
    exact ⟨same.symm,by omega⟩

/-- The ceiling and exact public price do not guarantee a positive
future payment. A two-atom fee requires at least three effective atoms. -/
theorem survives_fee {g fee x : Nat} :
    fee < cutAmount g x ↔ (fee+1) * max retainedLimit g ≤ x * retainedLimit := by
  rw [Disclosure.normalized]
  exact Nat.le_div_iff_mul_le (Nat.lt_of_lt_of_le retained_positive (Nat.le_max_left _ _))

end Renewal
