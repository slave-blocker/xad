import Offers

/-! Conditional numerical disclosure along a known linked sequence.
Input is public metadata and any expressly assumed side information.
No probability distribution or unlinkability assumption enters. -/
namespace Renewal
open Xad

namespace Disclosure

structure Leg where
  band : Range
  fee : Nat
  denominator : Nat
  deriving Repr, DecidableEq

def Leg.output (l : Leg) (x : Nat) := cutAmount l.denominator (x - l.fee)

/-- A known lineage with successive public upper and lower bounds,
fees and cut rates. The last range can encode a later observation. -/
def Feasible (last : Range) : List Leg → Nat → Prop
  | [], x => last.Has x
  | l :: ls, x => l.band.Has x ∧ l.fee < x ∧ Feasible last ls (l.output x)

def lower (g k : Nat) := (k * max retainedLimit g + retainedLimit - 1) / retainedLimit

theorem normalized (g x : Nat) :
    cutAmount g x = x*retainedLimit / max retainedLimit g := by
  unfold cutAmount
  split
  · next le => rw [Nat.max_eq_left le,Nat.mul_div_cancel _ retained_positive]
  · next gt => rw [Nat.max_eq_right (by omega)]

theorem lower_spec (g k x : Nat) :
    lower g k ≤ x ↔ k ≤ cutAmount g x := by
  have pos := retained_positive
  have div : 0 < max retainedLimit g := by omega
  rw [lower,normalized,Nat.le_div_iff_mul_le div,← Nat.lt_succ_iff,Nat.div_lt_iff_lt_mul pos,
    Nat.succ_mul]
  omega

theorem lower_pos (g k : Nat) : 0 < lower g (k+1) := by
  have h := lower_spec g (k+1) 0
  rw [normalized,Nat.zero_mul,Nat.zero_div] at h
  omega

def inverse (l : Leg) (b : Range) : Range :=
  l.band.meet ⟨l.fee + max 1 (lower l.denominator b.lo),
    l.fee + lower l.denominator (b.hi+1) - 1⟩

theorem inverse_exact (l : Leg) (b : Range) (x : Nat) :
    (inverse l b).Has x ↔ l.band.Has x ∧ l.fee < x ∧ b.Has (l.output x) := by
  have lo := lower_spec l.denominator b.lo (x-l.fee)
  have hi := lower_spec l.denominator (b.hi+1) (x-l.fee)
  have pos := lower_pos l.denominator b.hi
  simp only [inverse,Range.meet,Range.Has,Leg.output]
  omega

def possible (last : Range) : List Leg → Range
  | [] => last
  | l :: ls => inverse l (possible last ls)

theorem possibilities (last : Range) (ls : List Leg) (x : Nat) :
    (possible last ls).Has x ↔ Feasible last ls x := by
  induction ls generalizing x with
  | nil => rfl
  | cons l ls ih => rw [possible,inverse_exact,Feasible,ih]

def width (r : Range) := r.hi+1-r.lo

theorem exact_count (last : Range) (ls : List Leg) :
    let b := possible last ls
    let xs := List.range' b.lo (width b)
    xs.length = width b ∧ xs.Nodup ∧ ∀ x, x ∈ xs ↔ Feasible last ls x := by
  dsimp only
  refine ⟨List.length_range' _ _ _,List.nodup_range' _ _,?_⟩
  intro x
  rw [← possibilities,List.mem_range'_1]
  unfold Range.Has width
  omega

theorem lower_small {g : Nat} (small : g ≤ retainedLimit) (k : Nat) :
    lower g k = k := by
  have h := lower_spec g k k
  have h' := (lower_spec g k (lower g k)).mp (Nat.le_refl _)
  simp only [cutAmount,if_pos small] at h h'
  omega

/-- After paying fee f the next record inherits at most u-f. This
models an observer who already knows which output is renewed each time. -/
def chain (f : Nat) : Nat → Nat → List Leg
  | 0, _ => []
  | n+1, u => ⟨⟨f+1,u⟩,f,retainedLimit⟩ :: chain f n (u-f)

theorem chain_interval (f n u : Nat) (bounded : u ≤ capacity) :
    possible ⟨1,capacity⟩ (chain f (n+1) u) = ⟨(n+1)*f+1,u⟩ := by
  induction n generalizing u with
  | zero =>
    simp only [chain,possible,inverse,Range.meet,lower_small (Nat.le_refl _)]
    congr 1 <;> omega
  | succ n ih =>
    rw [chain,possible,ih _ (by omega)]
    simp only [inverse,Range.meet,lower_small (Nat.le_refl _),Nat.succ_mul]
    congr 1 <;> omega

theorem twelve_fees :
    possible ⟨1,capacity⟩ (chain 2 12 16498) = ⟨25,16498⟩ ∧
    width (possible ⟨1,capacity⟩ (chain 2 12 16498)) = 16474 := by
  rw [chain_interval 2 11 16498 (by decide)]
  decide

/-- A varying reported maximum can disclose almost everything even
without publishing a single exact amount. -/
theorem smaller_announcement :
    possible ⟨1,capacity⟩ [⟨⟨8193,16384⟩,2,0⟩,⟨⟨8193,16384⟩,2,0⟩,⟨⟨3,8192⟩,2,0⟩] =
      ⟨8195,8196⟩ := by decide

end Disclosure
end Renewal
