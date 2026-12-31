import Families.Linked

/-! A concrete history where inferring the bound from slots is strictly
more permissive than the old width of the whole supply. -/
namespace Renewal
open Xad
open OrdinalSerial (Frame View Admit due newLow newHigh)
open Families

def earlyIssue := period * 264000

theorem threshold (n : Nat) :
    earlyIssue + n * 16500 ≤ retainedLimit ↔ n ≤ 5523399 := by
  unfold earlyIssue retainedLimit capacity reserve maxProver period
  omega

theorem threshold_residual :
    retainedLimit - (earlyIssue + 5523399*16500) = 3637 ∧
    2*earlyIssue - retainedLimit = 102312863 := by decide

/-- An upper-budget test, not a count of network transactions. -/
theorem first_cut_upper {v : Tape} {b : Notice} {n : Nat}
    (cap : v.current.hi + b.issuance + due b.height ≤ earlyIssue)
    (grossCap : (incoming v.prior.table b.sheets).hi ≤ n*16500) (slots : n ≤ 5523399) :
    (byRows v b).hi + due b.height ≤ retainedLimit := by
  have room := (threshold n).mpr slots
  simp only [byRows,Range.flow,Range.add]
  omega

theorem clean_old {v s} (t : Tracks v s) (clean : v.dust = .exact 0) :
    value s.prior.left = s.pools.prior := by
  have h := t.dust
  have bound := t.sound.priorBound
  simp only [clean,Range.exact,Range.Has] at h
  omega

theorem first_parent {q k x log v s u t} (before : Path q (logAt 0) u s)
    (prior : Boundary 0 (migrated x 0) x u s) (later : Path q log v t)
    (w : InPeriod 1 last s.prior s.marks v t) (amount : k = t.pools.stock) :
    t.pools.current = 91238136000 ∧ k = 182476536000 := by
  have old := clean_old before.track prior.empty.clean
  have initial := before.track.current
  have stock := prior.stock
  have recent := clean_old later.track w.clean
  rw [w.old,old] at recent
  have now := later.track.current
  rw [w.current] at now
  rw [prior.empty.value] at initial
  rw [show last*rate 1 = 91238136000 by decide] at now
  rw [show period*rate 0 = 91238400000 by decide,migrated] at stock
  simp only [Range.exact,Range.Has,Pools.stock] at now initial stock amount
  omega

/-- The arithmetic obstruction even allows the old lower bound to
indicate the public minimum gross of three atoms. -/
theorem broad_obstruction {F : Type} {u : View F} {f : Frame F}
    (stock : 182476536000 ≤ u.stockHi) (carry : u.nowLo ≤ 91238136000)
    (nonnegative : u.nowLo ≤ u.nowHi) (lo : f.lo ≤ 3) (hi : capacity ≤ f.hi)
    (issue : f.issue = 264000) (noBurn : f.batch.burn = 0) :
    ¬ (newLow u f = newHigh u f ∨ newHigh u f + due f.height ≤ retainedLimit) := by
  simp only [newLow,newHigh,issue,noBurn,Nat.sub_zero]
  unfold retainedLimit reserve maxProver capacity period at *
  omega

/-- No extra quote is needed even for the first cutoff. The quantifiers
on the former rule range over all correctly enclosing former views. -/
theorem strict_gain {q x : Nat} (hq : 2^254 ≤ q) (lo : 3 ≤ x) (hi : x ≤ 16498) :
    ∃ log v s,
      Path q log v s ∧ Audit .strict v (renewNotice 0) 0 ∧
      (renewNotice 0).sheets.all Sheet.unquoted = true ∧
      (∀ (F : Type) (u : View F) (f : Frame F),
        s.pools.stock ≤ u.stockHi → u.nowLo ≤ s.pools.current → s.pools.current ≤ u.nowHi →
        f.lo ≤ 3 → capacity ≤ f.hi → f.issue = 264000 → f.batch.burn = 0 →
        ¬ (newLow u f = newHigh u f ∨ newHigh u f + due f.height ≤ retainedLimit)) := by
  obtain ⟨u,s,path,past⟩ := realization hq 0 (x := x) (by omega) hi
  obtain ⟨v,t,later,w⟩ := fill hq path past.empty past.small last_in
  have old : Boundary 0 (migrated x 0) x u s := by simpa using past
  have accepted := (renew_close hq later old w lo hi).pass later w
  have pair := first_parent path old later w rfl
  refine ⟨_,_,_,later,accepted,rfl,?_⟩
  intro F y f stock low high
  rw [pair.2] at stock
  rw [pair.1] at low high
  exact broad_obstruction stock low (Nat.le_trans low high)

end Renewal
