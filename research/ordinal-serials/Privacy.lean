import Ledger

/-! What the monetary numbers disclose. Equality of reduced observations
does not assert indistinguishability of real transcripts. -/
namespace OrdinalSerial
open Xad Xad.Scalar
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}
variable {v : View F} {s : State} {used : Nat} {f : Frame F} {e : Nat}

/-- Even deleting every explicit amount leaves a decoder if exact
reports are kept. This statement concerns the reference reports. -/
theorem decode_seal (opening issued burned moved kept lost reduced : Nat)
    (expiry : lost + moved = opening)
    (balance : kept + reduced + burned = issued + moved) :
    moved = kept + reduced + burned - issued ∧ moved = opening - lost := by omega

theorem decode_prefix (opening issued burned used prior current : Nat)
    (remaining : prior + used = opening) (running : current + burned = issued + used) :
    (prior,current) = (opening-used,issued+used-burned) ∧
    used = opening-prior ∧ used = current+burned-issued := by
  exact ⟨Prod.ext (by dsimp; omega) (by dsimp; omega),by omega,by omega⟩

/-- A public close procedure for arbitrary prefixes, including a suffix
with no further migration, suffices to reconstruct each solo amount. -/
theorem public_close {α : Type} (expire : α → Nat) (a b : α) (initial used amount : Nat)
    (first : expire a + used = initial) (second : expire b + (used+amount) = initial) :
    amount = expire a - expire b := by omega

/-- Across the whole integer interval, the reduction is constant exactly
in the two cases accepted at the cut. The remaining-subsidy guard is
stronger before the cut. -/
theorem exact_threshold {lo hi : Nat} (order : lo ≤ hi) :
    (∀ n, lo ≤ n → n ≤ hi → n - retainedLimit = hi - retainedLimit) ↔
      unambiguous lo hi := by
  unfold unambiguous
  constructor
  · intro h
    have := h lo (Nat.le_refl _) order
    omega
  · intro h n a b
    omega

theorem expiry_bounds (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e)
    (cut : f.seal) :
    let loss := expiry s.pools (materialize s f).master
    v.stockLo - v.nowHi - f.hi ≤ loss ∧ loss ≤ v.stockHi - v.nowLo - f.lo := by
  have sealedStep : (materialize s f).master.seal := cut
  have stock := tr.stock
  unfold Pools.stock at stock
  have now := tr.bounds
  have band := bounds hq tr ok
  simp only [expiry,if_pos sealedStep]
  change v.stockLo - v.nowHi - f.hi ≤ s.pools.prior - f.batch.moved ∧
    s.pools.prior - f.batch.moved ≤ v.stockHi - v.nowLo - f.lo
  omega

theorem difference {a b x y : Nat} (first : a = x) (second : b = x+y) :
    y = b - a := by omega

theorem lone_unknown (others alone report : Nat) (eq : others + alone = report) :
    alone = report - others := by omega

/-- Even a secret length cannot vary between exact interpretations of
the very same binding and fixed parameters. -/
theorem same_record {x y u} (hq : 2^254 ≤ q)
    (hx : x ≤ capacity) (hy : y ≤ capacity)
    (one : Represents m.direction u (m.ofNat x))
    (two : Represents m.direction u (m.ofNat y)) : x = y :=
  lift_transfer hq (by omega) (by omega)
    (m.modulus (Laws.cancel m.nonzero (one.symm.trans two)))

/-- Universal independent acceptance for each receipt under a common
public record cannot bind two distinct exact splits. -/
theorem independent_receipts {accept : Nat → Nat → Prop} {budget a b x y : Nat}
    (tight : ∀ l r, accept 0 l → accept 1 r → l + r ≤ budget)
    (left : accept 0 a) (right : accept 1 b)
    (left' : accept 0 x) (right' : accept 1 y)
    (first : a+b = budget) (second : x+y = budget) : a = x ∧ b = y := by
  have h := tight a y left right'
  have k := tight x b left' right
  omega

/-- Actual transfers occupy disjoint, consecutive renewal serials until
a cut. At a cut, start a new namespace after the last such interval. -/
def interval (n : Nat) (f : Frame F) : Span := ⟨n,f.batch.moved⟩

theorem interval_funded (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    (interval used f).finish ≤ capacity ∧
    f.lo ≤ (interval used f).width ∧ (interval used f).width ≤ f.hi ∧
    (¬f.seal → (interval used f).finish = nextPos used f) := by
  have left := tr.origin
  have debit := (charges hq tr ok).1
  have band := bounds hq tr ok
  refine ⟨show used + f.batch.moved ≤ capacity by omega, band.1,band.2.1,?_⟩
  intro mid
  simp [interval,Span.finish,nextPos,mid]

/-- Every interleaving with intervening aggregate gap has this property. -/
theorem no_overlap (a b : Span) (gap : Nat) (later : b.start = a.finish + gap)
    (i : Nat) : ¬ (a.has i ∧ b.has i) := by
  unfold Span.has
  omega

/-- Arithmetical observation of a pair of continuing receipts. The same
per-lane fee and the same cut apply to either. A failed renewal is visible. -/
structure Round where
  gross : Nat
  fee : Nat

def reports : List Round → Nat → Nat → List (Option Nat)
  | [], _, _ => []
  | r :: rs, a, b =>
    let x := cutAmount r.gross a
    let y := cutAmount r.gross b
    if r.fee < x ∧ r.fee < y then
      some (x+y) :: reports rs (x-r.fee) (y-r.fee)
    else [none]

theorem recurring_swap (rs : List Round) (a b : Nat) :
    reports rs a b = reports rs b a := by
  induction rs generalizing a b with
  | nil => rfl
  | cons r rs ih =>
    simp only [reports]
    split <;> split
    · rw [Nat.add_comm (cutAmount r.gross a), ih]
    · omega
    · omega
    · rfl

/-- Same first total, then a later floor can separate the two assignments. -/
theorem floor_leak :
    let rs := [Round.mk 100 2, Round.mk (retainedLimit + 1) 2]
    reports rs 5 7 = [some 12, none] ∧ reports rs 6 6 = [some 12, some 6] := by
  decide

/-- A constant-sum ambiguity region for one release. -/
theorem feasible_pair {loA hiA loB hiB n x : Nat} :
    (∃ y, loA ≤ x ∧ x ≤ hiA ∧ loB ≤ y ∧ y ≤ hiB ∧ x+y=n) ↔
      max loA (n-hiB) ≤ x ∧ x ≤ hiA ∧ x + loB ≤ n := by
  constructor
  · rintro ⟨y,h⟩
    omega
  · intro h
    exact ⟨n-x,by omega⟩

end OrdinalSerial

namespace OrdinalSerial
open Xad

/-- Sufficient condition for dropping all numerical hints at this step.
It does not depend on the actual migration or even its proof width. -/
theorem blanket {F : Type} (v : View F) (f : Frame F)
    (room : v.stockHi + f.issue + due f.height ≤ retainedLimit + f.batch.burn)
    (funded : f.batch.burn ≤ v.stockHi + f.issue) :
    newHigh v f + due f.height ≤ retainedLimit := by
  unfold newHigh
  omega

/-- Upper padding never compounds across seals on the new current side.
It is bounded by the sum of widths added since the most recent reset. -/
theorem padding {F : Type} {v : View F} {f : Frame F} {curr moved spare : Nat}
    (upper : v.nowHi ≤ curr + spare) (lower : f.lo ≤ moved) :
    newHigh v f ≤ curr + moved + f.issue - f.batch.burn + spare + (f.hi - f.lo) := by
  unfold newHigh
  omega

/-- When current accounting is fresh at a cut, no older uncertainty
affects the new price, even if the opening stock was only bounded. -/
theorem exact_recovery {F : Type} {v : View F} {f : Frame F}
    (clean : v.nowLo = v.nowHi) (exact : f.lo = f.hi)
    (possible : newLow v f ≤ newHigh v f) : newLow v f = newHigh v f := by
  unfold newLow newHigh at *
  omega

/-- A common upper bound need not change with repeated fees or cuts.
The same reasoning applies individually to every lane of a batch. -/
theorem stable_limit {w cap : Nat} (under : w ≤ cap) (fee gross : Nat) :
    cutAmount gross (w-fee) ≤ cap :=
  Nat.le_trans (cut_subset _ _) (by omega)

/-- Endpoints can differ in every linked observation, indefinitely up to
the smaller receipt's fee budget. The maximum spans are unchanged. -/
theorem recurring_band {x y fee n cap : Nat} (pos : 0 < fee) (diff : x < y)
    (live : (n+1)*fee < x) (wide : y ≤ cap) :
    fee < x - n*fee ∧ x - n*fee < y - n*fee ∧ y - n*fee ≤ cap := by
  rw [Nat.succ_mul] at live
  omega

end OrdinalSerial

namespace OrdinalSerial

/-- A common ceiling chosen from public headroom fits every affordable
value in the class. No secret-dependent binary search for a smaller band. -/
theorem clipped {lo amount common room : Nat} (minimum : lo ≤ amount)
    (member : amount ≤ common) (fits : amount ≤ room) :
    lo ≤ amount ∧ amount ≤ min common room ∧ min common room ≤ room := by omega

/-- Two full-width nonnegative offsets fit precisely inside the class. -/
theorem complement_iff {lo amount hi : Nat} (positive : 0 < lo) (cap : hi ≤ Xad.capacity) :
    (∃ x y, x ≤ Xad.capacity - 1 ∧ y ≤ Xad.capacity - 1 ∧
      amount = x + lo ∧ amount + y = hi) ↔ lo ≤ amount ∧ amount ≤ hi := by
  constructor
  · rintro ⟨x,y,h⟩
    omega
  · intro h
    exact ⟨amount-lo,hi-amount,by omega⟩

end OrdinalSerial
