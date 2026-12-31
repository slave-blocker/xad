import Counts
import FloorSum

/-! Strict policy keeps the aggregate reduction exact. The optional
receipt policy can also accept a cut with hidden excess when every possible
receipt has exactly the same price and the post-cut stock is exactly L. -/
namespace Renewal
open Xad

namespace Floor

theorem ordered {n : Nat} {f g : Nat → Nat} (le : ∀ i < n, f i ≤ g i) :
    sum n f ≤ sum n g := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    rw [sum.eq_2 f,sum.eq_2 g]
    exact Nat.add_le_add (ih (fun i h => le i (by omega))) (le n (by omega))

theorem equal_iff {n : Nat} {f g : Nat → Nat} (le : ∀ i < n, f i ≤ g i) :
    sum n f = sum n g ↔ ∀ i < n, f i = g i := by
  refine ⟨?_,same⟩
  induction n with
  | zero => intro _ i h; omega
  | succ n ih =>
    intro h i hi
    have old : ∀ i < n, f i ≤ g i := fun i lt => le i (by omega)
    have early := ordered old
    have last := le n (by omega)
    rw [sum.eq_2 f,sum.eq_2 g] at h
    by_cases atEnd : i = n
    · subst i; omega
    · exact ih old (by omega) i (by omega)

end Floor

def cost (b : Range) (g : Nat) :=
  Floor.fast (b.hi+1-b.lo) (max retainedLimit g) retainedLimit (b.lo*retainedLimit)

theorem exact_cost (b : Range) (g : Nat) :
    cost b g = Floor.sum (b.hi+1-b.lo) (fun i => cutAmount g (b.lo+i)) := by
  rw [cost,Floor.fast_correct,Floor.slow]
  apply Floor.same
  intro i _
  rw [Nat.add_comm (i * _),← Nat.add_mul]
  unfold cutAmount
  split
  · next le => rw [Nat.max_eq_left le,Nat.mul_div_cancel _ retained_positive]
  · next gt => rw [Nat.max_eq_right (by omega)]

theorem cost_iff {g : Range} (ordered : g.lo ≤ g.hi) (b : Range) :
    cost b g.lo = cost b g.hi ↔
      ∀ x, b.Has x → cutAmount g.hi x = cutAmount g.lo x := by
  rw [exact_cost,exact_cost,eq_comm,Floor.equal_iff (fun i _ => cut_anti ordered (b.lo+i))]
  constructor
  · intro all x hx
    unfold Range.Has at hx
    have eq := all (x-b.lo) (by omega)
    rwa [Nat.add_sub_of_le hx.1] at eq
  · intro all i hi
    apply all
    unfold Range.Has
    omega

def stable (g : Range) (t : Table) :=
  t.all fun r => decide (cost r.span g.lo = cost r.span g.hi)

/-- Equality of sums cannot hide unequal individual prices. A larger
denominator can only decrease each term, so there is no cancellation. -/
theorem stable_iff {g : Range} (ordered : g.lo ≤ g.hi) (t : Table) :
    stable g t = true ↔
      ∀ r ∈ t, ∀ x, r.span.Has x → ∀ actual, g.Has actual →
        cutAmount actual x = cutAmount g.hi x := by
  simp only [stable,List.all_eq_true,decide_eq_true_eq]
  constructor
  · intro test r hr x hx actual h
    have eq := (cost_iff ordered r.span).mp (test r hr) x hx
    have a := cut_anti h.1 x
    have b := cut_anti h.2 x
    omega
  · intro all r hr
    apply (cost_iff ordered _).mpr
    intro x hx
    exact (all r hr x hx g.lo ⟨Nat.le_refl _,ordered⟩).symm

inductive Policy
  | strict
  | receipts
  deriving Repr, DecidableEq

def Allowed (policy : Policy) (g : Range) (t : Table) (sealing : Bool) (remaining : Nat) :=
  g.lo = g.hi ∨ g.hi + remaining ≤ retainedLimit ∨
  (policy = .receipts ∧ sealing = true ∧ retainedLimit < g.lo ∧ stable g t = true)

instance (p : Policy) (g : Range) (t : Table) (s : Bool) (n : Nat) :
    Decidable (Allowed p g t s n) := by unfold Allowed; infer_instance

theorem strict_iff (g : Range) (t : Table) (s : Bool) (n : Nat) :
    Allowed .strict g t s n ↔ g.lo = g.hi ∨ g.hi+n ≤ retainedLimit := by
  simp [Allowed]

theorem strict_reduction {g : Range} {t s n actual} (h : g.Has actual)
    (ok : Allowed .strict g t s n) :
    actual - retainedLimit = g.hi - retainedLimit := by
  have := (strict_iff _ _ _ _).mp ok
  unfold Range.Has at h
  omega

theorem stable_price {p g t s n actual} (ok : Allowed p g t s n) (h : g.Has actual)
    {r : Record} (hr : r ∈ t) {x} (hx : r.span.Has x) :
    cutAmount actual x = cutAmount g.hi x := by
  rcases ok with eq | small | ⟨_,_,_,test⟩
  · have : actual = g.hi := by unfold Range.Has at h; omega
    rw [this]
  · have le : actual ≤ retainedLimit := Nat.le_trans h.2 (by omega)
    simp only [cutAmount,if_pos le,if_pos (show g.hi ≤ retainedLimit by omega)]
  · exact (stable_iff h.order t).mp test r hr x hx actual h

theorem price_records {p g t s n actual cs} (ok : Allowed p g t s n) (h : g.Has actual)
    (a : Aligned t cs) :
    cs.map (scaled actual) = cs.map (scaled g.hi) := by
  apply List.map_congr_left
  intro c hc
  suffices existsRec : ∃ r ∈ t, r.span.Has c.atoms by
    obtain ⟨r,hr,hx⟩ := existsRec
    simp only [scaled,stable_price ok h hr hx]
  clear ok
  induction a with
  | nil => simp at hc
  | @cons t cs r x _ bound _ ih =>
    rcases List.mem_cons.mp hc with rfl | tail
    · exact ⟨r,by simp,bound⟩
    · obtain ⟨w,hw,inside⟩ := ih tail
      exact ⟨w,by simp [hw],inside⟩

/-- Nonzero reduction can be private while total loss and the post-cut
stock remain fixed. This branch is only available in receipt mode. -/
theorem combined_loss {before old current : Nat} (sum : before = old+current)
    (large : retainedLimit ≤ current) :
    old + (current-retainedLimit) = before-retainedLimit ∧
    min current retainedLimit = retainedLimit := by omega

end Renewal
