import Availability.Masters

/-! Lift the single-payment checks over several independent solos
in the same master. The public schedule is independent of x. -/
namespace Renewal.Availability
open Xad Families
open OrdinalSerial (Frame materialize due)

inductive Prefix (q : Nat) : Families.Log → List (Block × Nat) → Tape → State → Prop
  | first {xs v s} : Realized q (logAt 0) xs v s → Prefix q (logAt 0) xs v s
  | add {log xs v s f ss} :
      Prefix q log xs v s → Report q v s f ss → Separate s f.payments ss →
      f.payments.length ≤ 16 → Audit .strict v (notice (F := Unit) f ss) 0 →
      Prefix q (log ++ [(notice f ss,0)]) (xs ++ [(materialize s f,0)])
        (install v (notice f ss)) (advance s (materialize s f))

variable {q x day n k : Nat} {s : State} {v : Tape} {log : Families.Log}
variable {xs : List (Block × Nat)}

theorem checked (hq : 2^254 ≤ q) (run : Prefix q log xs v s) :
    Tracks v s ∧ Prepared v ∧ replay .strict start log = some v ∧
    Run q unrestricted initial xs s := by
  induction run with
  | first prev => exact verified hq prev
  | @add log xs v s f ss _ h _ _ ok ih =>
    obtain ⟨track,_,num,run⟩ := ih
    refine ⟨h.install_step hq track ok,prepared_next ok,?_,.extend run (h.accepted track ok) trivial⟩
    rw [pruned num]
    change (check .strict v (notice f ss) 0).bind some = _
    rw [check_ok.mpr ⟨ok,rfl⟩]
    rfl

structure Stage (q x day n : Nat) (log : Families.Log) (v : Tape) (s : State) : Prop where
  state : OpenAt x n v s
  ready : Prepared v
  valid : ∃ xs, Prefix q log xs v s
  tip : v.tip = period + day
  total : s.pools.current = 264000 * day + paid x n
  upper : v.current.hi ≤ 264000 * day + n*16500

theorem origin (hq : 2^254 ≤ q) (low : 3 ≤ x) (hi : x ≤ 16498) :
    ∃ v s, Stage q x 0 0 (logAt 0) v s := by
  obtain ⟨v,s,path,empty,inv,small,marks⟩ := first_period hq (by omega : 0 < x) hi
  obtain ⟨xs,history⟩ := path.realization
  have t := path.track.current
  rw [empty.value] at t
  refine ⟨_,_,⟨path.track,inv,small,low,hi,?_⟩,path.ready,⟨xs,.first history⟩,
    empty.tip,Nat.eq_zero_of_le_zero t.2,?_⟩
  · intro j _
    simp only [marks,mark,List.mem_singleton,Tag.serial.injEq,key]
    split <;> omega
  · rw [empty.value]; exact Nat.le_refl _

theorem early {i : Nat} (inDay : i < period) :
    nextHeight (period+i) = period+(i+1) ∧
    subsidy (period+(i+1)) = 264000 ∧
    264000 * (i+1) + due (period+(i+1)) = 91238400000 := by
  have no : period+i ≠ 7*period := by unfold period at *; omega
  have reward : subsidy (period+(i+1)) = 264000 :=
    constant_rate (k := 1) (i := i+1) (by omega) inDay
  refine ⟨by rw [nextHeight,if_neg no,Nat.add_assoc],reward,?_⟩
  unfold due
  rw [reward]
  unfold period at *
  split <;> omega

theorem scheduled (a : Stage q x day n log v s)
    (lt : day < period) (size : k ≤ 16) : Scheduled v (master x (day+1) n k) 0 := by
  obtain ⟨order,reward,_⟩ := early lt
  have amount := totals x (day+1) n k
  refine ⟨by rw [a.tip,order]; rfl,rfl,.inl rfl,a.ready.1,?_,rfl⟩
  rw [amount.2.1,amount.2.2,Nat.add_zero]
  exact (wages _ k size).trans (congrArg (· + 2*k) reward.symm)

theorem forward (a : Stage q x day n log v s)
    (lt : day < period) (budget : n+k ≤ count)
    (cap : (incoming v.prior.table (sheets n k)).hi ≤ k*16500) :
    (gross v (visible (day+1) n k)).hi ≤ 264000*(day+1)+(n+k)*16500 ∧
    (gross v (visible (day+1) n k)).hi + due (period+(day+1)) ≤ retainedLimit := by
  have h := a.upper
  have le : (gross v (visible (day+1) n k)).hi ≤ (byRows v (visible (day+1) n k)).hi :=
    Nat.min_le_left _ _
  have sub := (early lt).2.1
  simp only [byRows,Range.flow,Range.add,Notice.issuance,visible,sub,Nat.add_zero] at le
  have pay := (early lt).2.2
  unfold visible
  have fit : 91238400000 + (n+k)*16500 ≤ retainedLimit := by
    unfold count retainedLimit reserve maxProver capacity period at *
    omega
  omega

theorem advance_day (hq : 2^254 ≤ q) (a : Stage q x day n log v s)
    (lt : day+1 < period) (size : k ≤ 16) (budget : n+k ≤ count) :
    ∃ w t, Stage q x (day+1) (n+k) (log ++ [(visible (day+1) n k,0)]) w t := by
  let f := master x (day+1) n k
  let b := visible (day+1) n k
  let block := materialize s f
  have tr := a.state.track
  obtain ⟨xs,prev⟩ := a.valid
  obtain ⟨rep,separate,cap⟩ := reports hq a.state (Nat.le_succ_of_le budget) (day+1)
  have pay := scheduled a (by omega) size
  have room := forward a (by omega) budget cap
  have test : Audit .strict v (notice f (sheets n k)) 0 :=
    (rep.admit_iff tr pay).mpr (.inr (.inl room.2))
  have small : f.payments.length ≤ 16 := by
    simp only [f,master,frame,List.length_map,List.length_range']; exact size
  have ver := Prefix.add prev rep separate small test
  have openDay : (period+(day+1))%period ≠ 0 := unsealed (k := 1) (i := day+1) (by omega) lt
  have clear : ¬ block.master.seal := openDay
  have no : b.seal ≠ true := fun h => openDay (of_decide_eq_true h)
  have same : (advance s block).prior.issued = s.prior.issued := by
    rw [advance,if_neg clear]; rfl
  have ts : block.tags = (List.range' n k).map mark := tags x (day+1) n k
  have debit := a.state.available
  refine ⟨install v b,advance s block,⟨rep.install_step hq tr test,⟨?_,?_⟩,?_,a.state.low,
    a.state.high,?_⟩,prepared_next test,⟨_,ver⟩,installed_tip v b,?_,?_⟩
  · rw [same]; exact debit.payment
  · rw [same]; exact debit.shares
  · simp only [install,if_neg no]; exact a.state.small
  · intro j lj
    have old := a.state.fresh j (by omega)
    rw [advance,if_neg clear]
    change mark j ∉ s.olderMarks ++ (s.recentMarks ++ block.tags)
    rw [← List.append_assoc,ts]
    intro mem
    rcases List.mem_append.mp mem with early | late
    · exact old early
    · obtain ⟨i,hi,eq⟩ := List.mem_map.mp late
      have := mark_injective eq
      have := List.mem_range'_1.mp hi
      omega
  · rw [advance_pools,finish,if_neg clear]
    change s.pools.current + f.batch.moved + f.issue - f.batch.burn = _
    have agg := totals x (day+1) n k
    have amt : f.issue = 264000 := (early (by omega : day < period)).2.1
    rw [a.total,amt,agg.2.2]
    have eq : f.batch.moved + paid x n = paid x (n+k) := agg.1
    omega
  · simp only [install,if_neg no]; exact room.1

end Renewal.Availability
