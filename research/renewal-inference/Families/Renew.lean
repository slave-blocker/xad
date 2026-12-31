import Families.Initial

/-! One renewal in the final height, entirely independent of any other
renewal. All prior credits except the carried receipt expire. -/
namespace Renewal.Families
open Xad
open OrdinalSerial (Frame)

def oldCoin (k x : Nat) := coin k 0 x
def ring (k x : Nat) := oldCoin k x :: others k
def pick (k x : Nat) : Pick := ⟨ring k x,oldCoin k x,(oldCoin k x).tag⟩
def renew (k x : Nat) : Payment :=
  ⟨[pick k x],[],[coin (k+1) 0 (x-2)],x,2,0⟩

def ids (k : Nat) := 0 :: (others k).map Coin.slot
def renewalInput (k : Nat) : RenewalInput := ⟨ids k,0,2,none⟩
def solo (k : Nat) := Sheet.cross [renewalInput k]
def renewFrame (k x : Nat) :=
  frame (opening (k+2)) [renew k x] (minted (k+1) period 2)

theorem row_ids (k x) :
    slots (pick k x) = ids k ∧ (ids k).length = 16 := by
  refine ⟨rfl,?_⟩
  simp only [ids,List.length_cons,List.length_map,(source_length k).2]

theorem member_times (k) :
    ((List.range 15).map (fun i => (monthDay i - 1)/21600) ++ [(period-1)/21600]) =
      List.range 16 ∧ (ids k).Nodup := by
  constructor
  · decide
  · have eq : ids k = ids 0 := by
      simp only [ids,others,List.map_map,Function.comp_def,monthly,miner,coin]
    rw [eq]; decide

variable {q k x previous : Nat} {s t : State} {v u : Tape} {log : Log}

theorem source_ok (old : Boundary k previous x u s)
    (w : InPeriod (k+1) last s.prior s.marks v t) :
    (pick k x).bound ∧ ring k x ⊆ t.prior.issued ∧ (pick k x).stamp ∉ t.marks := by
  rw [w.old,w.tags]
  refine ⟨⟨List.mem_cons_self _ _,rfl⟩,?_,old.fresh⟩
  intro c hc
  rcases List.mem_cons.mp hc with rfl | rest
  · exact old.receipt
  · exact old.decoys rest

theorem renew_local (q : Nat) (old : Boundary k previous x u s)
    (w : InPeriod (k+1) last s.prior s.marks v t)
    (lo : 3 ≤ x) (hi : x ≤ 16498) :
    Local q t.prior.issued t.current.issued (renew k x) := by
  obtain ⟨bound,inside,_⟩ := source_ok old w
  have cap : 16498 ≤ capacity := by decide
  refine ⟨?_,?_,?_,?_,?_,?_,?_,by change 1+0 ≤ 64; decide,by change 1 ≤ 64; decide,
    by change 2 ≤ capacity; decide,Nat.le_trans hi cap,rfl,?_⟩
  · simpa only [renew,Bound,List.mem_singleton,forall_eq] using bound
  · simp [renew,Bound]
  · intro c hc; rw [List.mem_singleton.mp hc]; exact inside bound.1
  · simp [renew,selected]
  · intro c hc; rw [List.mem_singleton.mp hc]
    exact Nat.le_trans hi cap
  · simp [renew,selected]
  · intro c hc; rw [List.mem_singleton.mp hc]
    change x-2 ≤ capacity
    omega
  · change (x+0+0)%q = (x-2+0+2)%q
    exact congrArg (· % q) (by omega)

theorem renew_line (path : Path q log v t) (old : Boundary k previous x u s)
    (w : InPeriod (k+1) last s.prior s.marks v t) (lo : 3 ≤ x) :
    Line v.prior.table v.now.table (renew k x) (solo k) := by
  obtain ⟨linked,inside,_⟩ := source_ok old w
  have bound : (row v.prior.table (ids k)).Has x := by
    have seen := path.track.old.align.lookup (inside linked.1)
    exact row_mem (is := ids k) (List.mem_cons_self _ _) seen
  have money : ((renewalInput k).gross v.prior.table).Has x :=
    ⟨Nat.max_le.mpr ⟨bound.1,lo⟩,bound.2⟩
  refine ⟨rfl,rfl,rfl,rfl,?_,.cons rfl (money.sub (Range.point 2)) .nil⟩
  exact money.add (Range.point 0)

theorem renew_small (k x) (v : Tape) (prev : Small smallMax v.prior.table) :
    Small smallMax (issueRecords v (notice (renewFrame k x) [solo k])) := by
  simp only [issueRecords,notice,renewFrame,frame,additions,List.append_nil,List.map_nil,
    award_records]
  apply Small.merge
  · intro r hr
    simp only [solo,Sheet.outputs,List.map_cons,List.map_nil,List.mem_singleton] at hr
    rw [hr]
    change (row v.prior.table (ids k)).hi - 2 ≤ smallMax
    exact Nat.le_trans (Nat.sub_le _ _) (prev.row _)
  · apply small_rewards
    have := (rates (k+1)).2.1
    unfold smallMax
    omega

theorem renew_close (hq : 2^254 ≤ q) (path : Path q log v t)
    (old : Boundary k previous x u s) (w : InPeriod (k+1) last s.prior s.marks v t)
    (lo : 3 ≤ x) (hi : x ≤ 16498) :
    Closing q (k+1) (x-2) v t (renewFrame k x) [solo k] := by
  refine ⟨single_report hq (renew_local q old w lo hi) (renew_line path old w lo) rfl ?_ ?_,
    ?_,rfl,rfl,?_,rfl,rfl,?_,renew_small k x v w.prev,?_,?_⟩
  · simp [stamps,renew]
  · simp only [stamps,renew,List.append_nil,List.map_cons,List.map_nil,List.mem_singleton,
      forall_eq]; exact (source_ok old w).2.2
  · apply Describes.solo (a := pick k x) (c := coin (k+1) 0 (x-2)) (x := x) (fee := 2)
    · refine ⟨?_,?_,(source_ok old w).2.1⟩
      · rw [(row_ids k x).1]; exact (row_ids k x).2
      · rw [(row_ids k x).1]; exact (member_times k).2
    · change 0 < x-2; omega
    · decide
    · change x-2+2 = x; omega
  · simp only [renewFrame,Frame.batch,frame,one,renew,Nat.add_zero,earned]; rfl
  · change (row v.prior.table (ids k)).hi + 0 + 0 ≤ smallMax
    simp only [Nat.add_zero]
    exact w.prev.row _
  · simp only [renewFrame,Frame.batch,frame,one,renew]
    exact List.mem_cons_self _ _
  · simp only [renewFrame,Frame.tags,Frame.batch,frame,one,renew,stamps,List.append_nil,
      List.map_cons,List.map_nil,List.mem_singleton,pick,oldCoin,coin,Tag.serial.injEq]
    omega

end Renewal.Families
