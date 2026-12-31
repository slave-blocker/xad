import Families.Calendar

/-! All but the last height of each period. A natural-number induction
checks 345,599 steps without unfolding a list of millions of receipts. -/
namespace Renewal.Families
open Xad
open OrdinalSerial (Frame materialize)

def passive (k i : Nat) := frame (baseHeight k + i) [] (minted k i 0)
def paidLog (k : Nat) : Nat → Log
  | 0 => []
  | i+1 => paidLog k i ++ [(notice (passive k (i+1)) [],0)]

structure Empty (k : Nat) (v : Tape) (s : State) : Prop where
  tip : v.tip = opening k
  value : v.current = .exact 0
  table : v.now = vacant
  clean : v.dust = .exact 0
  recent : s.recentMarks = []

structure InPeriod (k i : Nat) (prior : Inventory) (marks : List Tag)
    (v : Tape) (s : State) : Prop where
  tip : v.tip = atStep k i
  current : v.current = .exact (i*rate k)
  table : Small 16500 v.now.table
  prev : Small smallMax v.prior.table
  clean : v.dust = .exact 0
  old : s.prior = prior
  tags : s.marks = marks
  recent : s.recentMarks = []
  rewards : ∀ j, 0 < j → j ≤ i → miner k j 0 ∈ s.current.issued

variable {q k i : Nat} {s : State} {v : Tape} {log : Log}

theorem Empty.begin_period (e : Empty k v s) (prev : Small smallMax v.prior.table) :
    InPeriod k 0 s.prior s.marks v s :=
  ⟨e.tip,by rw [Nat.zero_mul,e.value],by rw [e.table]; exact Small.empty _,
    prev,e.clean,rfl,rfl,e.recent,fun _ pos le => False.elim (by omega)⟩

theorem no_cut_price {b : Notice} (no : b.seal ≠ true) (blank : b.sheets = [])
    (award : b.extra = 0) {n : Nat} (exactStart : v.current = .exact n)
    (ordered : (gross v b).lo ≤ (gross v b).hi) :
    (install v b).current = .exact (n + subsidy b.height) := by
  have within : (gross v b).Within (byRows v b) := Range.meet_left _ _
  simp only [byRows,Range.Within,exactStart,Range.add,Range.flow,Notice.issuance,
    Notice.burn,award,blank,incoming,Range.exact,total_nil,Nat.add_zero,Nat.sub_zero] at within
  simp only [install,if_neg no]
  generalize gross v b = g at ordered within ⊢
  cases g
  simp only [Range.exact] at *
  congr 1 <;> omega

theorem issue_plain (v : Tape) (h) (rs : List Coin) :
    issueRecords v (notice (frame h [] rs) []) = rs.map reward := by
  simp only [issueRecords,notice,frame,additions,List.nil_append,List.map_nil,
    List.append_nil,award_records]

theorem quiet_small {h n : Nat} {rs : List Coin} {b : Notice} (same : b = notice (frame h [] rs) [])
    (before : Small n v.now.table) (no : b.seal ≠ true) (next : Small n (rs.map reward)) :
    Small n (install v b).now.table := by
  simp only [install,if_neg no,newAfter]
  apply Small.merge before
  rw [same,issue_plain]
  exact next

theorem fill_next {prior marks} (hq : 2^254 ≤ q) (path : Path q log v s)
    (state : InPeriod k i prior marks v s) (lt : i+1 < period) :
    let f := passive k (i+1)
    let b := notice f []
    let w := install v b
    let t := advance s (materialize s f)
    Path q (log ++ [(b,0)]) w t ∧ InPeriod k (i+1) prior marks w t := by
  let f := passive k (i+1)
  let b := notice f []
  have order : baseHeight k + (i+1) = nextHeight v.tip := by
    rw [state.tip,next_step k (by omega)]
  have paid := constant_rate k (i := i+1) (by omega) (by omega)
  have pay : value (minted k (i+1) 0) = subsidy (baseHeight k + (i+1)) := by
    rw [earned,Nat.add_zero,paid]
  have ok : Audit .strict v b 0 := quiet_valid path order pay
  have report : Report q v s f [] := quiet_report _ _ _ _ _
  have openBlock : ¬ (materialize s f).master.seal := unsealed k (by omega : 0 < i+1) lt
  have no : b.seal ≠ true := fun h => openBlock (of_decide_eq_true h)
  refine ⟨path.extend hq report .plain ok,?_,?_,?_,?_,?_,?_,?_,?_,?_⟩
  · rw [installed_tip]; rfl
  · have eq := no_cut_price (b := b) no rfl rfl state.current (report.gross_exact path.track).order
    have payRate : subsidy b.height = rate k := paid
    rw [payRate,← Nat.succ_mul] at eq
    exact eq
  · exact quiet_small (v := v) (b := b) (h := baseHeight k+(i+1)) (rs := minted k (i+1) 0)
      rfl state.table no (by apply small_rewards; rw [Nat.add_zero]; exact (rates k).2.1)
  · change Small smallMax (install v b).prior.table
    simp only [install,if_neg no]
    exact state.prev
  · change (install v b).dust = _
    simp only [install,if_neg no]; exact state.clean
  · change (advance s (materialize s f)).prior = _
    rw [advance,if_neg openBlock]
    exact state.old
  · change (advance s (materialize s f)).marks = _
    rw [advance,if_neg openBlock]
    change s.olderMarks ++ (s.recentMarks ++ []) = marks
    rw [List.append_nil]; exact state.tags
  · change (advance s (materialize s f)).recentMarks = []
    rw [advance,if_neg openBlock]
    change s.recentMarks ++ [] = []
    rw [state.recent]; rfl
  · intro j pos le
    change miner k j 0 ∈ (advance s (materialize s f)).current.issued
    rw [advance,if_neg openBlock]
    change miner k j 0 ∈ s.current.issued ++ (minted k (i+1) 0 ++ [])
    by_cases last : j = i+1
    · subst j; rw [List.append_nil]
      exact List.mem_append.mpr (.inr (first_issued k _))
    · exact List.mem_append.mpr (.inl (state.rewards j pos (by omega)))

theorem fill (hq : 2^254 ≤ q) (path : Path q log v s) (empty : Empty k v s)
    (small : Small smallMax v.prior.table) (lt : i < period) :
    ∃ w t, Path q (log ++ paidLog k i) w t ∧ InPeriod k i s.prior s.marks w t := by
  induction i with
  | zero =>
    rw [paidLog,List.append_nil]
    exact ⟨v,s,path,empty.begin_period small⟩
  | succ i ih =>
    obtain ⟨w,t,prior,state⟩ := ih (by omega)
    rw [paidLog,← List.append_assoc]
    exact ⟨_,_,fill_next hq prior state lt⟩

end Renewal.Families
