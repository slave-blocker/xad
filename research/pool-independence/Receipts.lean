import Core

/-! Public sums on a branch of the credit machine. No public balance,
reserve, forecast, payment selection or private amount is an input to
the summation. The second projection uses the aggregate reward payout. -/
namespace Independent
open Xad

inductive Basis
  | issuance
  | payout

structure Delta where
  incoming : Nat
  moved : Nat
  outgoing : Nat
  deriving DecidableEq

/-- Two projections of an already checked body. The second requires only
the public sum of rewards, gross renewal amounts and transaction fees. -/
def observe (basis : Basis) (b : Body) : Delta :=
  let moved := total Payment.moved b.payments
  match basis with
  | .issuance => ⟨b.issue, moved, total Payment.burn b.payments⟩
  | .payout => ⟨value b.rewards, moved, total Payment.fee b.payments⟩

theorem payment_totals (ps : List Payment) :
    total Payment.moved ps = (collect ps).moved ∧
    total Payment.burn ps = (collect ps).burn ∧
    total Payment.fee ps = (collect ps).fee := by
  induction ps with
  | nil => exact ⟨rfl, rfl, rfl⟩
  | cons p ps ih =>
    simp only [total_cons, collect, join, ih.1, ih.2.1, ih.2.2, and_self]

theorem observe_exact (basis : Basis) {b : Body}
    (reward : value b.rewards + b.batch.burn = b.issue + b.batch.fee) :
    (observe basis b).moved = b.batch.moved ∧
    (observe basis b).incoming + b.batch.burn = b.issue + (observe basis b).outgoing := by
  obtain ⟨moved, burn, fee⟩ := payment_totals b.payments
  cases basis <;> simp [observe, moved, burn, fee, Body.batch] at *
  exact reward

/-- Add before subtracting. A block's burns can exceed its issuance. -/
def funded (ds : List Delta) (n : Nat) :=
  n + total Delta.outgoing ds = total Delta.incoming ds + total Delta.moved ds

def grossOf (ds : List Delta) :=
  total Delta.incoming ds + total Delta.moved ds - total Delta.outgoing ds

theorem gross_exact {ds n} (h : funded ds n) : grossOf ds = n := by
  unfold grossOf funded at *
  omega

theorem fund_next {ds n k} {d : Delta} {issue burn : Nat}
    (h : funded ds n) (paid : d.incoming + burn = issue + d.outgoing)
    (credit : k + burn = n + d.moved + issue) : funded (d :: ds) k := by
  simp only [funded, total_cons] at *
  omega

structure Tape where
  tip : Nat
  closed : List Delta
  recent : List Delta
  deriving DecidableEq

def blank : Tape := ⟨0, [], []⟩

/-- A closing block belongs to the period it closes. Use branch order
even when height labels repeat. Both lists are newest first. -/
def recordDelta (t : Tape) (height : Nat) (d : Delta) : Tape :=
  if height % period = 0 then ⟨height, d :: t.recent, []⟩
  else ⟨height, t.closed, d :: t.recent⟩

def tape (basis : Basis) (xs : List (Body × Nat)) :=
  xs.foldl (fun t x => recordDelta t x.1.height (observe basis x.1)) blank

theorem tape_snoc (basis xs b e) :
    tape basis (xs ++ [(b,e)]) = recordDelta (tape basis xs) b.height (observe basis b) := by
  simp [tape]

def labels (xs : List Entry) := xs.map fun x => (x.body, x.earned)

/-- Independently of the public machine and even with arbitrary scales,
the open sums equal the unconsumed current credits. This uses the
selector, payment and reward equations and exact removal of sources. -/
theorem open_credits {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q : Nat} {m : Encoding F q} {xs s losses}
    (hq : 2^254 ≤ q) (run : Path m start xs s losses) (basis : Basis) :
    funded (tape basis (labels xs)).recent (value s.current.left) := by
  induction run with
  | nil => rfl
  | @snoc xs s losses x prev h ih =>
    have now := (charges hq (conservation hq start_covered prev).1 h).2.1
    obtain ⟨moved, paid⟩ := observe_exact basis h.payout
    rw [← moved] at now
    simp only [labels, List.map_append, List.map_singleton, tape_snoc, recordDelta,
      step, Body.seal]
    split
    · rfl
    · exact fund_next ih paid now

end Independent
