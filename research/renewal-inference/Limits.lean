import Separation
import Fast

/-! Numerical observability and the boundary of the proof. -/
namespace Renewal
open Xad

namespace Families

def Encloses (q : Nat) (estimate : Log → Range) :=
  ∀ log xs v s, Realized q log xs v s → (estimate log).Has s.pools.stock

/-- Even an arbitrary alternative computation on the complete numerical
log must include these two endpoints. It cannot narrow them by rereading
earlier public data or processing candidate extensions of that same log. -/
theorem ambiguity {q : Nat} (hq : 2^254 ≤ q) {estimate : Log → Range}
    (correct : Encloses q estimate) :
    (estimate (logAt 12)).lo ≤ 2073600003 ∧
    2073616476 ≤ (estimate (logAt 12)).hi ∧
    16474 ≤ Disclosure.width (estimate (logAt 12)) := by
  obtain ⟨_,_,_,v,_,many⟩ := twelve hq
  obtain ⟨a,s,first,_,_,one,_⟩ := many 25 (by decide) (by decide)
  obtain ⟨b,t,second,_,_,two,_⟩ := many 16498 (by decide) (by decide)
  have low := (correct _ a v s first).1
  have high := (correct _ b v t second).2
  rw [one] at low
  rw [two] at high
  unfold Disclosure.width
  omega

theorem no_exact_stock {q : Nat} (hq : 2^254 ≤ q) (publish : Log → Nat) :
    ¬ ∀ log xs v s, Realized q log xs v s → publish log = s.pools.stock := by
  intro valid
  have fits : Encloses q (fun l => .exact (publish l)) := by
    intro l xs v s r
    dsimp only
    rw [valid l xs v s r]; exact Range.point _
  have gap := ambiguity hq fits
  simp only [Range.exact] at gap
  omega

theorem no_exact_total_loss {q : Nat} (hq : 2^254 ≤ q) (publish : Log → Nat) :
    ¬ ∀ log xs v s, Realized q log xs v s →
      issued log = s.pools.stock + publish log := by
  intro exactLoss
  apply no_exact_stock hq (fun log => issued log - publish log)
  intro log xs v s r
  rw [exactLoss log xs v s r,Nat.add_sub_cancel]

theorem replay_both {log v} (h : replay .strict start log = some v) :
    Fast.replay .strict (Fast.compact start) log = some (Fast.compact v) := by
  rw [Fast.replay_eq,h]; rfl

theorem numerical_width {q : Nat} (hq : 2^254 ≤ q) :
    ∃ v, replay .strict start (logAt 12) = some v ∧
      Fast.replay .strict (Fast.compact start) (logAt 12) = some (Fast.compact v) ∧
      16474 ≤ Disclosure.width v.stock := by
  obtain ⟨_,_,_,v,pass,many⟩ := twelve hq
  obtain ⟨_,s,first,_,_,one,_⟩ := many 25 (by decide) (by decide)
  obtain ⟨_,t,second,_,_,two,_⟩ := many 16498 (by decide) (by decide)
  have low := (verified hq first).1.stock.1
  have high := (verified hq second).1.stock.2
  rw [one] at low
  rw [two] at high
  refine ⟨v,pass,replay_both pass,?_⟩
  unfold Disclosure.width
  omega

end Families

/-- A public schedule by itself does not establish a funded fee. This
numerical test has no inputs at genesis. Interpreted payment evidence
must still be checked in addition to the public audit. -/
def impossibleFee : Notice :=
  ⟨1,[.standard [] [20] 1 0],[⟨1,264001⟩],[],0⟩

theorem separation_of_checks {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q : Nat} (m : Encoding F q) (hq : 2^254 ≤ q) :
    Audit .strict start impossibleFee 0 ∧
      ¬ ∃ (f : OrdinalSerial.Frame F) (ss : List Sheet), Checked m initial f ss ∧ notice f ss = impossibleFee := by
  refine ⟨by decide,?_⟩
  rintro ⟨f,ss,h,eq⟩
  have fees := (recorded hq genesis_tracks h).fee
  have funds := (debits_paid hq genesis_tracks h).funded
  have moved := (debits_paid hq genesis_tracks h).gross
  have public := congrArg Notice.fees eq
  change total Sheet.fee ss = 1 at public
  change f.batch.fee ≤ 0 + f.batch.moved at funds
  change f.batch.moved ≤ 0 at moved
  omega

end Renewal
