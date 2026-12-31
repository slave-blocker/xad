import Xad.Sources

/-! Interface from decoded payment proofs to the ledger. Arithmetic is
checked per transaction. A block can have arbitrarily many transactions.
The two source lists distinguish periods, not two fixed wallet owners. -/
namespace Xad

structure Payment where
  old : List Pick
  current : List Pick
  outputs : List Coin
  moved : Nat
  fee : Nat
  burn : Nat
  deriving DecidableEq, Repr

def Payment.inOld (p : Payment) := value (selected p.old)
def Payment.inNow (p : Payment) := value (selected p.current)
def Payment.credit (p : Payment) := value p.outputs

/-- A set of consequences of the payment verifier. Old inputs are at
their individually converted value. The congruences are projections of
the payment and aggregate binding equations. Neither is an integer equality
until ranges and dimensions have been used. -/
structure Local (q : Nat) (prior now : List Coin) (p : Payment) : Prop where
  linksOld : Bound p.old
  linksNow : Bound p.current
  lookupOld : selected p.old ⊆ prior
  lookupNow : selected p.current ⊆ now
  oldRange : ∀ c ∈ selected p.old, c.atoms ≤ capacity
  nowRange : ∀ c ∈ selected p.current, c.atoms ≤ capacity
  newRange : ∀ c ∈ p.outputs, c.atoms ≤ capacity
  inputCount : p.old.length + p.current.length ≤ 64
  outputCount : p.outputs.length ≤ 64
  feeRange : p.fee ≤ capacity
  movedRange : p.moved ≤ capacity
  migration : p.inOld % q = p.moved % q
  payment : (p.inOld + p.inNow) % q = (p.credit + p.fee) % q

/-- The properties of a block obtained by checking its constituent
payment proofs. They use no shared-source graph. -/
structure Balanced (prior now : List Coin) (p : Payment) : Prop where
  linksOld : Bound p.old
  linksNow : Bound p.current
  lookupOld : selected p.old ⊆ prior
  lookupNow : selected p.current ⊆ now
  migration : p.inOld = p.moved
  payment : p.inOld + p.inNow = p.credit + p.fee

theorem local_balance {q prior now p} (hq : 2^254 ≤ q) (h : Local q prior now p) :
    Balanced prior now p := by
  have a : p.inOld ≤ p.old.length * capacity := by
    simpa [Payment.inOld, value, selected] using
      total_bound Coin.atoms _ capacity h.oldRange
  have b : p.inNow ≤ p.current.length * capacity := by
    simpa [Payment.inNow, value, selected] using
      total_bound Coin.atoms _ capacity h.nowRange
  have c := total_bound Coin.atoms _ capacity h.newRange
  have hi := Nat.mul_le_mul_right capacity h.inputCount
  rw [Nat.add_mul] at hi
  have ho := Nat.mul_le_mul_right capacity h.outputCount
  have fee := h.feeRange
  have moved := h.movedRange
  change p.credit ≤ _ at c
  exact ⟨h.linksOld, h.linksNow, h.lookupOld, h.lookupNow,
    lift_transfer hq (by omega) (by omega) h.migration,
    lift_transfer hq (by omega) (by omega) h.payment⟩

def emptyPayment : Payment := ⟨[], [], [], 0, 0, 0⟩

def join (x y : Payment) : Payment :=
  ⟨x.old ++ y.old, x.current ++ y.current, x.outputs ++ y.outputs,
    x.moved + y.moved, x.fee + y.fee, x.burn + y.burn⟩

def collect : List Payment → Payment
  | [] => emptyPayment
  | p :: ps => join p (collect ps)

theorem bound_append {xs ys} (hx : Bound xs) (hy : Bound ys) : Bound (xs ++ ys) := by
  intro p hp
  rcases List.mem_append.mp hp with x | y
  · exact hx p x
  · exact hy p y

theorem lookup_append {xs ys stock} (hx : selected xs ⊆ stock) (hy : selected ys ⊆ stock) :
    selected (xs ++ ys) ⊆ stock := by
  intro c hc
  rw [selected, List.map_append] at hc
  rcases List.mem_append.mp hc with x | y
  · exact hx x
  · exact hy y

theorem balance_join {prior now x y} (hx : Balanced prior now x) (hy : Balanced prior now y) :
    Balanced prior now (join x y) := by
  refine ⟨bound_append hx.linksOld hy.linksOld, bound_append hx.linksNow hy.linksNow,
    lookup_append hx.lookupOld hy.lookupOld, lookup_append hx.lookupNow hy.lookupNow, ?_, ?_⟩
  · have a := hx.migration
    have b := hy.migration
    simp only [Payment.inOld, value, selected, join, List.map_append, total_append] at a b ⊢
    omega
  · have a := hx.payment
    have b := hy.payment
    simp only [Payment.inOld, Payment.inNow, Payment.credit, value, selected, join,
      List.map_append, total_append] at a b ⊢
    omega

theorem block_balance {q prior now ps} (hq : 2^254 ≤ q)
    (checked : ∀ p ∈ ps, Local q prior now p) : Balanced prior now (collect ps) := by
  induction ps with
  | nil =>
    constructor <;> simp [collect, emptyPayment, Bound, selected, Payment.inOld,
      Payment.inNow, Payment.credit, value]
  | cons p ps ih =>
    exact balance_join (local_balance hq (checked p (by simp)))
      (ih (fun t ht => checked t (by simp [ht])))

/-- Conversion and ordinary proofs both enter Local at their effective
value. Each renewal member contributes its own quotient. -/
structure Renewal where
  original : Nat
  paid : Nat
  rem : Nat
  deriving DecidableEq

theorem converted_batch {q k d} (hq : 2^254 ≤ q) (hk : k ≤ capacity)
    (hd : d ≤ capacity) (members : List Renewal)
    (valid : ∀ r ∈ members, r.original ≤ capacity ∧ r.paid ≤ 2 * capacity ∧
      r.rem < d ∧ (r.original * k) % q = (r.paid * d + r.rem) % q) :
    total (fun r => r.original * k / d) members = total Renewal.paid members := by
  induction members with
  | nil => rfl
  | cons r rs ih =>
    obtain ⟨ho, hp, hr, he⟩ := valid r (by simp)
    rw [total_cons, total_cons, conversion_quotient hq ho hp hk hd hr he,
        ih (fun s hs => valid s (by simp [hs]))]

end Xad
