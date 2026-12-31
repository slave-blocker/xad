import Separation
import Column

/-! The 16,498-atom example is one funding choice. Generalize the
integer funding arithmetic to a tree of ordinary two-to-one merges,
one split, then a linked sequence of solo payments without reductions.
This file does not schedule rings or blocks for the merge tree. -/
namespace Renewal.Larger
open Xad

/-- Leaves have consecutive, disjoint ordinal numbers. Idle levels
allow subtrees of different depths. Each merge pays exactly one atom. -/
inductive Tree : Nat → Nat → Nat → Nat → Nat → Prop
  | leaf (start) : Tree start 1 0 16500 0
  | wait {s m d x f} : Tree s m d x f → Tree s m (d+1) x f
  | join {s m n d x y f g} :
      Tree s m d x f → Tree (s+m) n d y g →
      Tree s (m+n) (d+1) (x+y-1) (f+g+1)

theorem budgets {s m d x f} (plan : Tree s m d x f) :
    0 < m ∧ m ≤ 2^d ∧ x = 16499*m+1 ∧ f+1 = m ∧ x+f = 16500*m := by
  induction plan with
  | leaf => decide
  | wait _ ih => rw [Nat.pow_succ]; omega
  | join _ _ a b => rw [Nat.pow_succ]; omega

theorem construct (d s m : Nat) (lo : 0 < m) (hi : m ≤ 2^d) :
    Tree s m d (16499*m+1) (m-1) := by
  induction d generalizing s m with
  | zero =>
    rw [show m = 1 by rw [Nat.pow_zero] at hi; omega]
    exact .leaf s
  | succ d ih =>
    rw [Nat.pow_succ] at hi
    by_cases one : m = 1
    · exact .wait (ih s m lo (by rw [one]; exact Nat.pow_pos (by decide)))
    have a := ih s (m/2) (by omega) (by omega)
    have b := ih (s+m/2) (m-m/2) (by omega) (by omega)
    have c := Tree.join a b
    rw [show m/2+(m-m/2) = m by omega,
      show 16499*(m/2)+1+(16499*(m-m/2)+1)-1 = 16499*m+1 by omega,
      show m/2-1+(m-m/2-1)+1 = m-1 by omega] at c
    exact c

def headroom := retainedLimit - earlyIssue

def upper (m : Nat) := min (16499*m-1) headroom

/-- The change must be positive. Reserve all scheduled subsidies and
pay the one-atom split fee plus two atoms for each later solo renewal. -/
def Affordable (m d rounds gross : Nat) :=
  ∃ amount fees change,
    Tree 0 m d amount fees ∧ 0 < change ∧ amount = gross + change + 1 ∧
    0 < gross - 2*rounds ∧ earlyIssue + gross ≤ retainedLimit

theorem exact_range {m d n x : Nat} (lo : 0 < m) (fits : m ≤ 2^d) :
    Affordable m d n x ↔ 2*n < x ∧ x ≤ upper m := by
  have room : earlyIssue ≤ retainedLimit := by decide
  unfold upper headroom
  constructor
  · rintro ⟨amount,fees,change,plan,pos,sum,remaining,limit⟩
    have := budgets plan
    omega
  · intro inside
    exact ⟨_,_,16499*m-x,construct d 0 m lo fits,by omega,by omega,by omega,by omega⟩

theorem larger_examples (x : Nat) :
    (Affordable 1 0 12 x ↔ 25 ≤ x ∧ x ≤ 16498) ∧
    (Affordable 607 10 12 x ↔ 25 ≤ x ∧ x ≤ 10014892) ∧
    (Affordable 5523734 23 12 x ↔ 25 ≤ x ∧ x ≤ 91136087137) := by
  rw [exact_range (m := 1) (d := 0) (by decide) (by decide),
    exact_range (m := 607) (d := 10) (by decide) (by decide),
    exact_range (m := 5523734) (d := 23) (by decide) (by decide)]
  exact ⟨Iff.rfl,Iff.rfl,Iff.rfl⟩

theorem widest (m : Nat) :
    upper m = headroom ↔ 5523734 ≤ m := by
  rw [upper,show headroom = 91136087137 by decide]; omega

/-- The very same single-column layout suffices at each step. The
amount-independent ceiling here is deliberately left fixed. -/
theorem linked_layout {m n x d} (lo : 0 < m) (fits : m ≤ 2^d) (ok : Affordable m d n x) :
    let netWidth := upper m - 2
    Packing.packed (Packing.single ((Uniform.placesFor netWidth).map Classic.Place.top)) = 8728 ∧
    ∀ i < n, let gross := x-2*i
             2 < gross ∧ gross ≤ upper m ∧
               Classic.Encodes (Uniform.placesFor netWidth) (gross-3) := by
  have h := (exact_range lo fits).mp ok
  have large : 75 ≤ upper m := by
    rw [upper,show headroom = 91136087137 by decide]; omega
  have cap : upper m ≤ capacity := Nat.le_trans (Nat.min_le_right _ _)
    (by decide : headroom ≤ capacity)
  refine ⟨(Packing.uniform_bytes (n := upper m-2) (by omega) (by omega)).1,?_⟩
  intro i lt
  dsimp only
  exact ⟨by omega,by omega,(Uniform.represents (by omega) (by omega)).mpr (by omega)⟩

end Renewal.Larger
