import Constraints

/-! Heterogeneous funding groups and a purely numerical test on all
interpretations. Arithmetic over natural numbers. -/
namespace ZeroPools.Ceilings
open Xad

variable {x y s g k amount : Nat} {xs ys : List Nat}

theorem price_mono (size : x ≤ y) : cutAmount g x ≤ cutAmount g y := by
  unfold cutAmount
  split
  · exact size
  · have positive : 0 < g := by omega
    exact (Nat.le_div_iff_mul_le positive).mpr (Nat.le_trans
      (Nat.div_mul_le_self _ _) (Nat.mul_le_mul_right _ size))

theorem price_sum (shared : x + y ≤ s) :
    cutAmount g x + cutAmount g y ≤ cutAmount g s := by
  unfold cutAmount
  split
  · exact shared
  · have positive : 0 < g := by omega
    apply (Nat.le_div_iff_mul_le positive).mpr
    rw [Nat.add_mul]
    have h := Nat.mul_le_mul_right retainedLimit shared
    rw [Nat.add_mul] at h
    exact Nat.le_trans (Nat.add_le_add (Nat.div_mul_le_self _ _) (Nat.div_mul_le_self _ _)) h

def first (g s : Nat) := cutAmount g (s-1)
def second (g s : Nat) := min (cutAmount g s) (2 * first g s) - first g s

/-- Two selected outputs are jointly bounded. Neither output alone
needs to be as small as the second marginal. -/
theorem siblings (left : 0 < x) (right : 0 < y) (shared : x + y ≤ s) :
    cutAmount g x ≤ first g s ∧ cutAmount g y ≤ first g s ∧
    cutAmount g x + cutAmount g y ≤ first g s + second g s := by
  have a : cutAmount g x ≤ first g s := price_mono (by omega)
  have b : cutAmount g y ≤ first g s := price_mono (by omega)
  have := price_sum (g := g) shared
  unfold second
  omega

/-- One step per group. A double consumes two distinct selected slots.
A single contributes at most the first bound of a pair and skips the
second, or consumes a singleton. -/
inductive Selection : List Nat → Nat → Nat → Prop
  | start : Selection [] 0 0
  | skip {u xs k a} : Selection xs k a → Selection (u :: xs) k a
  | one {u xs k a x} : Selection xs k a → x ≤ u → Selection (u :: xs) (k+1) (a+x)
  | two {u v xs k a z} : Selection xs k a → z ≤ u + v →
      Selection (u :: v :: xs) (k+2) (a+z)

def excess (t u : Nat) := u - t

theorem dual (choice : Selection xs k amount) (t : Nat) :
    amount ≤ k*t + total (excess t) xs := by
  induction choice with
  | start => simp
  | skip _ ih =>
    rw [total_cons]
    omega
  | one _ cap ih =>
    simp only [total_cons,excess,Nat.add_mul,Nat.one_mul] at *
    omega
  | two _ cap ih =>
    simp only [total_cons,excess,Nat.add_mul] at *
    omega

theorem reordering (perm : xs.Perm ys) (t : Nat) :
    total (excess t) xs = total (excess t) ys := by
  induction perm with
  | nil => rfl
  | cons _ _ ih => simp only [total_cons, ih]
  | swap => simp only [total_cons]; omega
  | trans _ _ left right => exact left.trans right

theorem top_cost (t : Nat) (above : ∀ n ∈ xs, t ≤ n) :
    xs.length * t + total (excess t) xs = total id xs := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have := above x (by simp)
    have rest := ih (fun n mem => above n (by simp [mem]))
    simp only [List.length_cons,total_cons,Nat.add_mul,excess,id] at *
    omega

theorem suffix (t : Nat) (below : ∀ n ∈ xs, n ≤ t) : total (excess t) xs = 0 := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    have := below x (by simp)
    have rest := ih (fun n mem => below n (by simp [mem]))
    simp only [total_cons,rest,Nat.add_zero,excess]
    omega

/-- Sort or partition the increments. The k largest suffice, for
arbitrary mixtures of one-slot and two-slot groups and eligible subsets.
The hypothesis describes the sorted partition, not a payment assignment. -/
theorem largest {top rest : List Nat} {t : Nat}
    (choice : Selection xs k amount) (perm : xs.Perm (top ++ rest)) (count : top.length = k)
    (above : ∀ n ∈ top, t ≤ n) (below : ∀ n ∈ rest, n ≤ t) :
    amount ≤ total id top := by
  have cost := dual choice t
  rw [reordering perm t,total_append,suffix t below,Nat.add_zero,← count,top_cost t above] at cost
  exact cost

end ZeroPools.Ceilings

namespace ZeroPools.Constraints
open Xad

variable {v : Window} {r : Offer} {p : Pools} {m d e : Nat}

/-- A stronger, optional integer test. It asks for funding in the entire
rectangle even before applying source distinctness or learning a debit.
The rectangle still needs to contain the interpretation being audited. -/
def universal (v : Window) (r : Offer) : Prop :=
  (r.high = 0 ∨ v.highM + r.high ≤ v.lowA) ∧
  r.fees ≤ v.issued + v.lowM + r.low

def every (v : Window) (r : Offer) : Prop :=
  ∀ p m d, Tracks v p m → r.low ≤ d ∧ d ≤ r.high →
    d ≤ p.prior ∧ r.fees ≤ p.current + d

theorem universal_sound (box : universal v r) : every v r := by
  intro p m d track covered
  unfold Tracks at track
  unfold universal at box
  omega

/-- Sharp for the stated observation. The witnesses for worst old
funding and worst fee funding need not be the same state. -/
theorem universal_iff (opening : v.lowA ≤ v.highA) (moves : v.lowM ≤ v.highM)
    (compatible : v.highM ≤ v.highA) (quiet : v.active = false → v.highM = 0)
    (interval : r.low ≤ r.high) : universal v r ↔ every v r := by
  refine ⟨universal_sound,?_⟩
  intro check
  let old : Pools := ⟨v.tip, v.lowA - v.highM, v.issued + v.highM⟩
  let young : Pools := ⟨v.tip, v.highA - v.lowM, v.issued + v.lowM⟩
  have large : Tracks v old v.highM := by
    refine ⟨rfl,rfl,?_,?_,moves,Nat.le_refl _,quiet⟩ <;> dsimp only [old] <;> omega
  have small : Tracks v young v.lowM := by
    refine ⟨rfl,rfl,?_,?_,Nat.le_refl _,moves,?_⟩
    · dsimp only [young]; omega
    · dsimp only [young]; omega
    · intro h; have := quiet h; omega
  have worst := (check old _ r.high large ⟨interval,Nat.le_refl _⟩).1
  have fees := (check young _ r.low small ⟨Nat.le_refl _,interval⟩).2
  dsimp only [old] at worst
  exact ⟨by omega,fees⟩

theorem universal_money (ok : Allowed v r e) (box : universal v r)
    (parent : Tracks v p m) (covered : r.low ≤ d ∧ d ≤ r.high) :
    good p (notice v r) e d ∧
    Tracks (advance v r) (finish p (build p (notice v r) d)) (migrate r m d) := by
  have safe := universal_sound box p m d parent covered
  exact ⟨accepted parent ok covered safe.1 safe.2,
    moved_forward parent ok covered safe.1 safe.2⟩

/-- When all that is known about the previous debit is [3,300],
there is a genuine 50-atom payment that fits only one interpretation.
An exact verifier needs additional evidence to distinguish these. -/
theorem competing_renewals :
    250 + 50 ≤ (300 : Nat) ∧ ¬300 + 50 ≤ (300 : Nat) ∧
    ¬∃ approve : Bool, (approve = true ↔ 250 + 50 ≤ (300 : Nat)) ∧
      (approve = true ↔ 300 + 50 ≤ (300 : Nat)) := by
  refine ⟨by decide,by decide,?_⟩
  rintro ⟨approved,yes,no⟩
  have := no.mp (yes.mpr (by decide))
  omega

end ZeroPools.Constraints
