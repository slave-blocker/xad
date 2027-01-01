import Visibility
import Groups
import Availability.Information

namespace ZeroPools
open Xad Renewal.Availability

/-! A hidden-state update can be a public algebraic operation without any
participant learning the sum. This alone gives no decision procedure. -/
variable {V A : Type}

theorem opaque_fold (means : V → Nat → Prop) (add : V → V → V)
    (correct : ∀ a b x y, means a x → means b y → means (add a b) (x+y))
    (xs : List (V × Nat)) (terms : ∀ z ∈ xs, means z.1 z.2)
    {start : V} {n : Nat} (opening : means start n) :
    means (xs.foldl (fun c z => add c z.1) start) (n + total Prod.snd xs) := by
  induction xs generalizing n start with
  | nil => exact opening
  | cons x xs ih =>
    rw [List.foldl_cons,total_cons,← Nat.add_assoc]
    exact ih (fun z hz => terms z (by simp [hz]))
      (correct _ _ _ _ opening (terms x (by simp)))

/-- A common local input is enough to rule out a universally correct
plaintext state update, even for an owner who knows the new debit exactly. -/
theorem local_update {x y d : Nat} {left right : V} (same : left = right)
    (diff : x ≠ y) (update : V → Nat → Nat) :
    ¬ (update left d = x+d ∧ update right d = y+d) := by
  rw [same]
  omega

/-- Cash out the abstract threshold test against the v15 positive room
function. These are hypothetical eligible demands, not arbitrary mined blocks. -/
theorem room_leak {W : Type} (ctx : W → Renewal.Capacity.Context)
    (observe : W → V) (verify : V → Nat → A → Prop)
    (completeSound : ∀ w d, 3 ≤ d → ((∃ a, verify (observe w) d a) ↔ (ctx w).fits d))
    {w t : W} (same : observe w = observe t) :
    (ctx w).room = (ctx t).room ∨ ((ctx w).room < 3 ∧ (ctx t).room < 3) := by
  apply room_partition (room := fun s => (ctx s).room) 3 verify _ same
  intro s d ready
  exact (completeSound s d ready).trans (Renewal.Capacity.positive_gate (by omega))

def within (s : State) (day : Nat) :=
  (proposal s day).master.created + OrdinalSerial.due (period+(day+1)) ≤ retainedLimit

/-- This covers every certificate verifier on an indistinguishable pair.
The low proposal fits the no-reduction guard, the high one does not.
Both payments pass the exact reference ledger independently. -/
theorem any_gate {q delay : Nat} (hq : 2^254 ≤ q) (last : delay < 327)
    (observe : State → V) (verify : V → A → Prop) :
    let day := completed + delay
    ∃ v s t, Pair q day (past delay) v s t ∧ within s day ∧ ¬within t day ∧
      (observe s = observe t →
        (∀ a, verify (observe t) a → within t day) →
        ∀ a, ¬verify (observe s) a) := by
  obtain ⟨v,s,t,h⟩ := histories hq last
  have yes : within s (completed+delay) := Nat.le_of_eq h.endLow
  have no : ¬within t (completed+delay) := by
    unfold within
    rw [h.endHigh]
    omega
  refine ⟨v,s,t,h,yes,no,?_⟩
  intro eq sound a proof
  rw [eq] at proof
  exact no (sound a proof)

/-- Public reduction reports are optional in this theorem. Even if the
verified message is a completely opaque certificate, agreement on the
*semantic* price forces disjoint sets of admissible messages. -/
theorem forced_signal {q : Nat} (hq : 2^254 ≤ q)
    (observe : State → V) (verify : V → A → Prop)
    (localPrice : V → A → Nat)
    (sound : ∀ v s x a, Outcome q x v s → verify (observe s) a →
      localPrice (observe s) a = cutAmount (proposal s (period-1)).master.created 16498) :
    ∃ v s t, Outcome q 3637 v s ∧ Outcome q 3638 v t ∧
      (observe s = observe t → ∀ a, ¬verify (observe s) a) := by
  obtain ⟨v,_,all⟩ := outcomes hq
  obtain ⟨s,lo⟩ := all 3637 (by decide) (by decide)
  obtain ⟨t,hi⟩ := all 3638 (by decide) (by decide)
  refine ⟨v,s,t,lo,hi,?_⟩
  intro eq a ok
  have one := (sound v s _ a lo ok).trans lo.price
  rw [eq] at one ok
  have two := (sound v t _ a hi ok).trans hi.price
  exact (by decide : kept 3637 ≠ kept 3638) (one.symm.trans two)

/-- A further leak without *any* public loss or price field. If the
post-cut stock can be read, the previous renewal is determined
below the limit. Above it the closing stock alone saturates. -/
theorem closing_classes {x y : Nat} :
    min (grossFor x) retainedLimit = min (grossFor y) retainedLimit ↔
      x = y ∨ (3637 ≤ x ∧ 3637 ≤ y) := by
  have : 3637 ≤ retainedLimit := by decide
  unfold grossFor
  omega

theorem joint_classes {x y : Nat} :
    (min (grossFor x) retainedLimit = min (grossFor y) retainedLimit ∧
     grossFor x - retainedLimit = grossFor y - retainedLimit) ↔ x = y := by
  rw [closing_classes,loss_for,loss_for]
  omega

/-- Even a class of *zero*-reduction histories with different stocks
cannot always stay merged when the next period starts. A fixed sequence of
prover awards can eventually place the cap between them. Arithmetic room
only, no entitlement or reachability assumption is inferred. -/
def fitsAward (opening spent extra : Nat) :=
  opening + period*6000 + spent + extra ≤ capacity

theorem award_separates {x y : Nat} (lo : 3 ≤ x) (lt : x < y) (hi : y ≤ 3637) :
    ∃ paid, fitsAward (grossFor x) paid 3657 ∧ ¬fitsAward (grossFor y) paid 3657 ∧
      fitsAward (grossFor y) paid 0 ∧ 20 ≤ paid ∧ paid ≤ maxProver := by
  refine ⟨maxProver+(3637-x)-3657,?_⟩
  unfold fitsAward grossFor retainedLimit reserve maxProver period capacity
  omega

end ZeroPools

namespace ZeroPools
open Xad Renewal.Availability

/-- All 16,496 possible previous amounts separate, even when only the
reduction is reported at the cut, if the state also supports exact room
tests for eligible two-award continuations with no new renewals. -/
theorem report_and_room {V A : Type} (state : Nat → V)
    (loss : V → Nat) (verify : V → Nat → A → Prop)
    (correct : ∀ x, 3 ≤ x → x ≤ 16498 → loss (state x) = grossFor x - retainedLimit)
    (test : ∀ x, 3 ≤ x → x ≤ 3637 → ∀ paid, 20 ≤ paid → paid ≤ maxProver →
      fitsAward (grossFor x) paid 0 →
      ((∃ a, verify (state x) paid a) ↔ fitsAward (grossFor x) paid 3657))
    {x y : Nat} (xlo : 3 ≤ x) (xhi : x ≤ 16498)
    (ylo : 3 ≤ y) (yhi : y ≤ 16498) (same : state x = state y) : x = y := by
  have sep : ∀ i j, 3 ≤ i → i < j → j ≤ 3637 → state i ≠ state j := by
    intro i j lo order hi eq
    obtain ⟨paid,yes,no,prior,low,high⟩ := award_separates lo order hi
    have earlier : fitsAward (grossFor i) paid 0 := by
      unfold fitsAward at yes ⊢
      omega
    have accepted := (test i lo (by omega) paid low high earlier).mpr yes
    rw [eq] at accepted
    exact no ((test j (by omega) hi paid low high prior).mp accepted)
  have cut := (correct x xlo xhi).symm.trans
    ((congrArg loss same).trans (correct y ylo yhi))
  rw [loss_for,loss_for] at cut
  by_cases lt : x < y
  · exact False.elim (sep x y xlo lt (by omega) same)
  by_cases gt : y < x
  · exact False.elim (sep y x ylo gt (by omega) same.symm)
  omega

end ZeroPools
