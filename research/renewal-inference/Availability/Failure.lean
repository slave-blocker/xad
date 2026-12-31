import Availability.Decision

/-! A one-atom difference in an earlier, independent receipt is
enough to block a fully funded solo through the last 327 positions
when the remaining traffic consists only of scheduled rewards. -/
namespace Renewal.Availability
open Xad Families
open OrdinalSerial (due)

structure Pair (q day : Nat) (log : Families.Log) (v : Tape) (s t : State) : Prop where
  low : Stage q 3637 day count log v s
  high : Stage q 3638 day count log v t
  left : Funded q day log v s
  right : Funded q day log v t
  endLow : (proposal s day).master.created + due (period+(day+1)) = retainedLimit
  endHigh : (proposal t day).master.created + due (period+(day+1)) = retainedLimit+1

variable {q delay day : Nat} {s t : State} {v : Tape} {log : Families.Log}

theorem histories (hq : 2^254 ≤ q) (lt : delay < 327) :
    ∃ v s t, Pair q (completed+delay) (past delay) v s t := by
  obtain ⟨v,s,low⟩ := prefix_exists (x := 3637) hq (by decide) (by decide) lt
  obtain ⟨w,t,high⟩ := prefix_exists (x := 3638) hq (by decide) (by decide) lt
  obtain ⟨_,first⟩ := low.valid
  obtain ⟨_,second⟩ := high.valid
  have eq := Option.some.inj ((checked hq first).2.2.1.symm.trans (checked hq second).2.2.1)
  subst w
  have days : completed+delay < period := by unfold completed lead busy period; omega
  refine ⟨v,s,t,low,high,funded hq low days,funded hq high days,?_,?_⟩
  · rw [value_due low days]; decide
  · rw [value_due high days]; decide

theorem conflict {x y d : Nat} {u : Range}
    (a : x+d = retainedLimit) (b : y+d = retainedLimit+1) (lo : u.Has x) (hi : u.Has y)
    (p : Policy) (table : Table) (sealing : Bool) : ¬ Allowed p u table sealing d := by
  unfold Allowed
  have low := lo.1
  have high := hi.2
  omega

theorem denied {b : Notice} (pair : Pair q day log v s t) (cover : Covers day v b)
    (p : Policy) :
    check p v b 0 = none ∧ Fast.check p (Fast.compact v) b 0 = none ∧
    ¬ Allowed p (givenAmount v b) (newAfter v b).table b.seal (due b.height) := by
  obtain ⟨one,oneExact⟩ := survives pair.low pair.left cover
  obtain ⟨two,twoExact⟩ := survives pair.high pair.right cover
  have fail : ¬ Audit p v b 0 := by
    rintro ⟨_,_,_,_,_,_,_,_,_,rule,_⟩
    rw [cover.atHeight] at rule
    exact conflict pair.endLow pair.endHigh one two _ _ _ rule
  have no : check p v b 0 = none := by rw [check,if_neg fail]
  refine ⟨no,by rw [Fast.check_eq,no]; rfl,?_⟩
  rw [cover.atHeight]
  exact conflict pair.endLow pair.endHigh oneExact twoExact _ _ _

/-- All truthful gross ceilings, including an exact upper ceiling
equal to the target, fail on the same public history. -/
def quotedTarget (day : Nat) (k : Nat) : Notice :=
  { publicView day with sheets := [.cross [input count (some k)]] }

theorem capped {k : Nat} (a : Funded q day log v s) (fits : 16500 ≤ k) :
    Covers day v (quotedTarget day k) := by
  have old := (original a).amount
  change ((input count).gross v.prior.table).Has 16500 at old
  exact ⟨rfl,rfl,⟨old.1,Nat.le_min.mpr ⟨fits,old.2⟩⟩,rfl,rfl⟩

/-- The witness has two realizations, one shared prefix, and the same
next 16,500-atom solo in every realization. No adverse scheduling after
a failed attempt is needed. The prefix after that point receives no
additional imports, extra awards or burns. -/
theorem blocked_window (hq : 2^254 ≤ q) (lt : delay < 327) :
    let d := completed+delay
    Shape (past delay) d count ∧
    ∃ v s t, Pair q d (past delay) v s t ∧
      Fast.replay .strict (Fast.compact start) (past delay) = some (Fast.compact v) ∧
      (∀ p, check p v (publicView d) 0 = none) ∧
      (∀ p k, 16500 ≤ k → check p v (quotedTarget d k) 0 = none) ∧
      ∀ p b, Covers d v b → Fast.check p (Fast.compact v) b 0 = none ∧
        ¬ Allowed p (givenAmount v b) (newAfter v b).table b.seal (due b.height) := by
  obtain ⟨v,s,t,pair⟩ := histories hq lt
  obtain ⟨_,pre⟩ := pair.low.valid
  exact ⟨prefix_shape delay,v,s,t,pair,replay_both (checked hq pre).2.2.1,
    fun p => (denied pair (original pair.left) p).1,
    fun p _ h => (denied pair (capped pair.left h) p).1,
    fun p _ cover => (denied pair cover p).2⟩

theorem cutoff (hq : 2^254 ≤ q) :
    ∃ v s t, Pair q (period-1) (past 326) v s t ∧
      (proposal s (period-1)).master.created = retainedLimit ∧
      (proposal t (period-1)).master.created = retainedLimit+1 ∧
      reduction (proposal s (period-1)).master = 0 ∧
      reduction (proposal t (period-1)).master = 1 ∧
      cutAmount (proposal s (period-1)).master.created 16498 = 16498 ∧
      cutAmount (proposal t (period-1)).master.created 16498 = 16497 := by
  obtain ⟨v,s,t,pair⟩ := histories (delay := 326) hq (by decide)
  have pastDay : completed+326 = period-1 := by decide
  rw [pastDay] at pair
  have low := pair.endLow
  have high := pair.endHigh
  rw [show due (period+(period-1+1)) = 0 by decide,Nat.add_zero] at low high
  have first : (proposal s (period-1)).master.seal := by
    change (period+(period-1+1))%period = 0
    decide
  have second : (proposal t (period-1)).master.seal := first
  refine ⟨v,s,t,pair,low,high,?_⟩
  rw [reduction,reduction,if_pos first,if_pos second,low,high]
  decide

end Renewal.Availability
