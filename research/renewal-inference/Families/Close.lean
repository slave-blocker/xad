import Families.Fill

/-! Common last-height argument for the initial split and every
subsequent independent renewal. -/
namespace Renewal.Families
open Xad
open OrdinalSerial (Frame materialize due)

def last := period-1

theorem last_in : last < period := by decide
theorem last_end : last+1 = period := by decide
theorem seal_day (k) : opening (k+1) % period = 0 := (open_bounds _).2

structure Boundary (k moved x : Nat) (v : Tape) (s : State) : Prop where
  empty : Empty (k+1) v s
  small : Small smallMax v.prior.table
  receipt : coin k 0 x ∈ s.prior.issued
  decoys : others k ⊆ s.prior.issued
  fresh : (coin k 0 x).tag ∉ s.marks
  stock : s.pools.stock = period * rate k + moved

variable {q k x : Nat} {s : State} {v : Tape} {log : Log} {prior : Inventory} {marks : List Tag}
variable {f : Frame Unit} {ss : List Sheet}

theorem close_height (w : InPeriod k last prior marks v s) :
    opening (k+1) = nextHeight v.tip := by
  rw [w.tip,next_step _ last_in,last_end]
  rfl

theorem issued_months (w : InPeriod k last prior marks v s) :
    sourceRow k ⊆ s.current.issued ∧ others k ⊆ s.current.issued := by
  constructor <;> intro c hc
  · obtain ⟨j,hj,rfl⟩ := List.mem_map.mp hc
    obtain ⟨lo,hi⟩ := member_month (List.mem_range.mp hj)
    exact w.rewards _ lo hi
  · obtain ⟨j,hj,rfl⟩ := List.mem_map.mp hc
    obtain ⟨lo,hi⟩ := member_month (Nat.lt_trans (List.mem_range.mp hj) (by decide : 15 < 16))
    exact w.rewards _ lo hi

theorem season_room (k) :
    last*rate k + smallMax + rate k ≤ retainedLimit := by
  have limit := (rates k).2.2.1
  unfold last smallMax retainedLimit reserve maxProver capacity period
  omega

theorem end_fits {b : Notice} (w : InPeriod k last prior marks v s)
    (height : b.height = opening (k+1)) (award : b.extra = 0)
    (size : (incoming v.prior.table b.sheets).hi ≤ smallMax) :
    (byRows v b).hi ≤ retainedLimit := by
  simp only [byRows,Range.flow,Range.add,w.current,Range.exact,Notice.issuance,height,award]
  have room := season_room k
  unfold rate at *
  omega

structure Closing (q k x : Nat) (v : Tape) (s : State) (f : Frame Unit) (ss : List Sheet) : Prop where
  checks : Report q v s f ss
  rows : Describes s f.payments ss
  height : f.height = opening (k+1)
  normal : f.award = 0
  fees : value f.miners + f.batch.burn = subsidy f.height + f.batch.fee
  noAward : value f.provers = 0
  noBurn : f.batch.burn = 0
  size : (incoming v.prior.table ss).hi ≤ smallMax
  small : Small smallMax (issueRecords v (notice f ss))
  newCoin : coin k 0 x ∈ f.batch.outputs
  unused : (coin k 0 x).tag ∉ f.tags

theorem Closing.price (endFrame : Closing q k x v s f ss)
    (w : InPeriod k last prior marks v s) :
    (gross v (notice f ss)).hi ≤ retainedLimit :=
  Nat.le_trans (Nat.min_le_left _ _)
    (end_fits (b := notice f ss) w endFrame.height endFrame.normal endFrame.size)

theorem Closing.pass (c : Closing q k x v s f ss) (path : Path q log v s)
    (w : InPeriod k last prior marks v s) : Audit .strict v (notice f ss) 0 := by
  have schedule : Scheduled v f 0 := ⟨c.height.trans (close_height w),c.normal,.inl c.normal,
    by rw [c.normal,Nat.add_zero]; exact path.ready.1,c.fees,c.noAward.trans c.normal.symm⟩
  apply (c.checks.admit_iff path.track schedule).mpr
  right; left
  rw [due,if_pos (c.height ▸ seal_day k : f.height % period = 0),Nat.add_zero]
  exact c.price w

theorem retain {g : Nat} (under : g ≤ retainedLimit) (xs : List Coin) :
    xs.map (scaled g) = xs := by
  induction xs with
  | nil => rfl
  | cons a xs ih => simp only [List.map_cons,ih,scaled,cutAmount,if_pos under]

theorem Closing.total (c : Closing q k x v s f ss) (path : Path q log v s)
    (w : InPeriod k last prior marks v s) :
    (materialize s f).master.created = period*rate k + f.batch.moved := by
  have cur := path.track.current
  rw [w.current] at cur
  have eq := Nat.le_antisymm cur.2 cur.1
  change s.pools.current = last*rate k at eq
  change s.pools.current + f.batch.moved + f.issue - f.batch.burn = _
  rw [eq,c.noBurn,Frame.issue,c.height,c.normal,Nat.add_zero,Nat.sub_zero]
  change last*rate k + f.batch.moved + rate k = _
  rw [Nat.add_right_comm,← Nat.succ_mul,show last.succ = period from last_end]

theorem close (hq : 2^254 ≤ q) (path : Path q log v s)
    (w : InPeriod k last prior marks v s) (c : Closing q k x v s f ss) :
    Path q (log ++ [(notice f ss,0)]) (install v (notice f ss)) (advance s (materialize s f)) ∧
    Boundary k f.batch.moved x (install v (notice f ss)) (advance s (materialize s f)) := by
  have endAt : f.height % period = 0 := by rw [c.height,seal_day]
  have cut : (materialize s f).master.seal := endAt
  have yes : (notice f ss).seal = true := decide_eq_true endAt
  have small := Nat.le_trans (c.checks.gross_exact path.track).2 (c.price w)
  have keep : (advance s (materialize s f)).prior.issued =
      s.current.issued ++ (f.batch.outputs ++ (f.miners ++ f.provers)) := by
    simp only [advance,if_pos cut,roll,retain small]
    rfl
  refine ⟨path.extend hq c.checks c.rows (c.pass path w),⟨?_,?_,?_,?_,?_⟩,?_,?_,?_,?_,?_⟩
  · rw [installed_tip]; exact c.height
  · simp only [install,if_pos yes]
  · simp only [install,if_pos yes]
  · simp only [install,if_pos yes,dustBound,if_pos (c.price w)]
  · simp only [advance,if_pos cut]
  · simp only [install,if_pos yes,Catalog.reduce,newAfter]
    exact ((w.table.wider (by decide : 16500 ≤ smallMax)).merge c.small).price _
  · rw [keep]
    exact List.mem_append.mpr (.inr (List.mem_append.mpr (.inl c.newCoin)))
  · rw [keep]
    exact fun _ mem => List.mem_append.mpr (.inl ((issued_months w).2 mem))
  · simp only [advance,if_pos cut,State.marks,w.recent,List.nil_append,List.append_nil]
    exact c.unused
  · rw [advance_pools,finish,if_pos cut]
    simp only [Pools.stock,Nat.add_zero,Nat.min_eq_left small]
    exact c.total path w

end Renewal.Families
