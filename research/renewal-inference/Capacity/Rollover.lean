import Capacity.Selection

/-! What is revealed even if a watcher links the entire path? Fix its
public rings and rooms. The local integer model assumes a single funded
input, no reduction, one output, and no competing private constraints.
It does not assign probabilities to real sources. -/
namespace Renewal.Capacity.Rollover
open Xad

structure Hop where
  fee : Nat
  other : Nat
  room : Nat
  deriving Repr, DecidableEq

def Hop.charge (h : Hop) (u : Nat) := max u h.other
def Hop.next (h : Hop) (u : Nat) := h.charge u - h.fee

def Hop.valid (h : Hop) (u : Nat) :=
  2 ≤ h.fee ∧ h.fee < h.charge u ∧ h.charge u ≤ h.room

/-- Deleting the selected slot from the maximum here is an analysis
device. The node only computes the full ring maximum. -/
theorem ring_hop (t : Table) (i : Nat) (decoys : List Nat) (dest fee room : Nat) :
    let a : RenewalInput := ⟨i::decoys,dest,fee,none⟩
    let h : Hop := ⟨fee,(row t decoys).hi,room⟩
    (incoming t [.cross [a]]).hi = h.charge (lookup i t).hi ∧
    (a.receipt t).span.hi = h.next (lookup i t).hi := by
  simp [incoming,Sheet.imports,sumInputs,RenewalInput.receipt,RenewalInput.gross,
    Range.add,Range.sub,Range.exact,Hop.next,Hop.charge,row,Range.hull]

def Valid : Nat → List Hop → Prop
  | _, [] => True
  | u, h::hs => h.valid u ∧ Valid (h.next u) hs

def lastLimit : Nat → List Hop → Nat
  | u, [] => u
  | u, h::hs => lastLimit (h.next u) hs

def peak : List Hop → Nat
  | [] => 0
  | h::hs => max h.other (h.fee + peak hs)

/-- A receipt can pay every public fee and leave a positive amount
inside the inherited limit at every step. -/
def Pays : Nat → Nat → List Hop → Nat → Prop
  | u, x, [], y => 0 < x ∧ x ≤ u ∧ y = x
  | u, x, h::hs, y =>
      h.valid u ∧ x ≤ u ∧ h.fee < x ∧ Pays (h.next u) (x-h.fee) hs y

variable {u x y lo hi : Nat} {hs : List Hop}

theorem paid_iff (ok : Valid u hs) :
    Pays u x hs y ↔ x ≤ u ∧ 0 < y ∧ x = y + total Hop.fee hs := by
  induction hs generalizing u x with
  | nil => simp only [Pays,total_nil]; omega
  | cons h hs ih =>
    obtain ⟨step,later⟩ := ok
    rw [Pays,ih later,total_cons]
    simp only [step,true_and,Hop.next,Hop.charge]
    omega

/-- Moving through an arbitrary number of windows shifts every
surviving amount by exactly the same total fee. -/
theorem possible_start (ok : Valid u hs) :
    (∃ y, Pays u x hs y) ↔ total Hop.fee hs < x ∧ x ≤ u := by
  constructor
  · rintro ⟨y,h⟩
    have := (paid_iff ok).mp h
    omega
  · intro h
    exact ⟨x - total Hop.fee hs,(paid_iff ok).mpr (by omega)⟩

theorem possible_end (ok : Valid u hs) :
    (∃ x, lo ≤ x ∧ x ≤ hi ∧ Pays u x hs y) ↔
      0 < y ∧ lo ≤ y + total Hop.fee hs ∧ y + total Hop.fee hs ≤ min hi u := by
  constructor
  · rintro ⟨x,_,_,h⟩
    have := (paid_iff ok).mp h
    omega
  · intro h
    exact ⟨y + total Hop.fee hs,by omega,by omega,(paid_iff ok).mpr (by omega)⟩

theorem preserved_distance {x' y' : Nat} (ok : Valid u hs)
    (first : Pays u x hs y) (second : Pays u x' hs y') :
    y' - y = x' - x ∧ (y = y' ↔ x = x') := by
  have a := (paid_iff ok).mp first
  have b := (paid_iff ok).mp second
  omega

/-- The ceiling follows the largest earlier limit, adjusted for
the fees already paid. A larger passive decoy can raise that ceiling. -/
theorem final_limit (ok : Valid u hs) :
    lastLimit u hs + total Hop.fee hs = max u (peak hs) := by
  induction hs generalizing u with
  | nil => simp [lastLimit,peak]
  | cons h hs ih =>
    obtain ⟨step,later⟩ := ok
    have eq := ih later
    have positive := step.2.1
    rw [lastLimit,total_cons,peak]
    unfold Hop.next Hop.charge at *
    omega

theorem gap_identity (ok : Valid u hs) (paid : Pays u x hs y) :
    lastLimit u hs - y = (u - x) + (peak hs - u) := by
  have := final_limit ok
  have eq := (paid_iff ok).mp paid
  omega

/-- The first public upper limit can force an amount when the total
fees leave room for only one positive final unit. -/
theorem unique_iff (ok : Valid u hs) (funds : total Hop.fee hs < u) :
    (∀ a b, (∃ y, Pays u a hs y) → (∃ y, Pays u b hs y) → a = b) ↔
    u = total Hop.fee hs + 1 := by
  simp only [possible_start ok]
  constructor
  · intro h
    exact h u (total Hop.fee hs + 1) (by omega) (by omega)
  · intro eq a b ha hb
    omega

/-- Sources still possible by public upper limits if someone already
knows a lower bound. Passing this filter does not prove ownership. -/
def candidates (t : Table) (ids : List Nat) (floor : Nat) :=
  ids.filter fun i => decide (floor ≤ (lookup i t).hi)

theorem candidate_required {t : Table} {ids : List Nat} {i floor : Nat}
    (member : i ∈ ids) (covered : x ≤ (lookup i t).hi) (known : floor ≤ x) :
    i ∈ candidates t ids floor :=
  List.mem_filter.mpr ⟨member,decide_eq_true (Nat.le_trans known covered)⟩

theorem sole_candidate {t : Table} {ids : List Nat} {i j floor : Nat}
    (member : i ∈ ids) (covered : x ≤ (lookup i t).hi) (known : floor ≤ x)
    (only : candidates t ids floor = [j]) : i = j := by
  have h := candidate_required member covered known
  simpa [only] using h

end Renewal.Capacity.Rollover
