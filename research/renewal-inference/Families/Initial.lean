import Families.Close

/-! Generate the first private amount by splitting a real 16,500-atom
miner share. A one-atom fee leaves x and 16,499-x. -/
namespace Renewal.Families
open Xad
open OrdinalSerial (Frame materialize)

theorem one (p : Payment) : collect [p] = p := by
  simp [collect,Xad.join,emptyPayment]

theorem single_report {q : Nat} {s : State} {v : Tape} {h : Nat} {p : Payment}
    {a : Sheet} {rewards : List Coin}
    (hq : 2^254 ≤ q) (proof : Local q s.prior.issued s.current.issued p)
    (info : Line v.prior.table v.now.table p a) (free : p.burn = 0)
    (once : (stamps (p.old ++ p.current)).Nodup)
    (fresh : ∀ t ∈ stamps (p.old ++ p.current), t ∉ s.marks) :
    Report q v s (frame h [p] rewards) [a] := by
  have bal := local_balance hq proof
  have zero : ∀ b : Range, b.add (.exact 0) = b := by intro b; rfl
  have data : Summary v.prior.table v.now.table p [a] := by
    refine ⟨info.old,info.current,info.fee,info.burn,?_,?_⟩
    · rw [incoming,incoming,zero]; exact info.gross
    · rw [additions,additions,List.append_nil]; exact info.outputs
  constructor
  · simp only [Frame.batch,frame,one]; exact bal
  · simp only [Frame.tags,Frame.batch,frame,one]; exact once
  · simp only [Frame.tags,Frame.batch,frame,one]; exact fresh
  · simp only [Frame.batch,frame,one,free]; exact Nat.zero_le _
  · simp only [Frame.batch,frame,one,free]; exact Nat.zero_le _
  · simp only [Frame.batch,frame,one]; exact data
  · intro _ _ mem; rw [List.mem_singleton.mp mem]; exact proof

def initialPick : Pick := ⟨sourceRow 0,monthly 0 0,(monthly 0 0).tag⟩

def divide (x : Nat) : Payment :=
  ⟨[],[initialPick],[coin 0 0 x,coin 0 1 (16499-x)],0,1,0⟩

def initialSheet : Sheet := .standard [(sourceRow 0).map Coin.slot] [0,1] 1 0

def firstFrame (x : Nat) :=
  frame (opening 1) [divide x] (minted 0 period 1)

theorem initial_source : initialPick.bound ∧ initialPick.source.atoms = 16500 := by
  refine ⟨⟨?_,rfl⟩,by decide⟩
  exact List.mem_map.mpr ⟨0,List.mem_range.mpr (by decide : 0 < 16),rfl⟩

variable {q x : Nat} {v : Tape} {s : State} {prior : Inventory} {log : Log}

theorem first_local (q : Nat) (w : InPeriod 0 last prior [] v s)
    (high : x ≤ 16498) :
    Local q s.prior.issued s.current.issued (divide x) := by
  have member : initialPick.source ∈ s.current.issued := (issued_months w).1 initial_source.1.1
  have cap : 16500 ≤ capacity := by decide
  refine ⟨?_,?_,?_,?_,?_,?_,?_,by change 0+1 ≤ 64; decide,by change 2 ≤ 64; decide,
    by change 1 ≤ capacity; decide,Nat.zero_le _,rfl,?_⟩
  · simp [divide,Bound]
  · simpa only [divide,Bound,List.mem_singleton,forall_eq] using initial_source.1
  · simp [divide,selected]
  · intro c hc; rw [List.mem_singleton.mp hc]; exact member
  · simp [divide,selected]
  · simp [divide,selected,initial_source.2,cap]
  · simp [divide,coin]; omega
  · change (0 + (initialPick.source.atoms + 0)) % q =
      (x + (16499-x+0) + 1) % q
    rw [initial_source.2]
    exact congrArg (· % q) (by omega)

theorem first_line (hq : 2^254 ≤ q) (path : Path q log v s)
    (w : InPeriod 0 last prior [] v s) (high : x ≤ 16498) :
    Line v.prior.table v.now.table (divide x) initialSheet := by
  have loc := first_local q w high
  have bal := local_balance hq loc
  have amount := (selected_total path.track.now.align bal.linksNow bal.lookupNow).sub
    (Range.point (divide x).fee)
  have pay := bal.payment
  have none : (divide x).inOld = 0 := rfl
  have cost : value (selected (divide x).current) - (divide x).fee = value (divide x).outputs := by
    change (divide x).inNow - (divide x).fee = (divide x).credit
    omega
  rw [cost] at amount
  exact ⟨rfl,rfl,rfl,rfl,Range.point _,(split_aligned amount).limited loc.newRange⟩

theorem initial_small (v : Tape) (x) (small : Small 16500 v.now.table) :
    Small smallMax (issueRecords v (notice (firstFrame x) [initialSheet])) := by
  have table := small.row ((sourceRow 0).map Coin.slot)
  simp only [issueRecords,notice,firstFrame,frame,additions,List.append_nil,List.map_nil,
    award_records]
  apply Small.merge
  · intro r hr
    simp only [Sheet.outputs,initialSheet,List.mem_map] at hr
    obtain ⟨raw,e,rfl⟩ := hr
    obtain ⟨slot,_,rfl⟩ := List.mem_map.mp e
    simp only [limited,Range.clip,Range.sub,Range.exact,estimate,Range.add,smallMax,if_neg (by decide : [0,1].length ≠ 1)]
    omega
  · exact small_rewards (k := 0) (i := period) (fee := 1) (by decide)

theorem initial_close (hq : 2^254 ≤ q) (path : Path q log v s)
    (w : InPeriod 0 last prior [] v s) (low : 0 < x) (high : x ≤ 16498) :
    Closing q 0 x v s (firstFrame x) [initialSheet] := by
  refine ⟨single_report hq (first_local q w high) (first_line hq path w high) rfl ?_ ?_,
    ?_,rfl,rfl,?_,rfl,rfl,Nat.zero_le _,initial_small v x w.table,?_,?_⟩
  · simp [stamps,divide]
  · rw [w.tags]; simp
  · apply Describes.ordinary (p := divide x) rfl
    · intro a ha
      rw [List.mem_singleton.mp ha]
      exact ⟨by decide,by decide,(issued_months w).1⟩
    · intro c hc
      simp [divide] at hc
      rcases hc with rfl | rfl
      · exact low
      · change 0 < 16499-x; omega
  · simp only [firstFrame,Frame.batch,frame,one,divide,Nat.add_zero,earned]
    rfl
  · simp only [firstFrame,frame,Frame.batch,one,divide]; exact List.mem_cons_self _ _
  · simp only [firstFrame,frame,Frame.tags,Frame.batch,one,divide,stamps,List.nil_append,
      List.map_cons,List.map_nil,List.mem_singleton]
    exact (by decide : (coin 0 0 0).tag ≠ initialPick.stamp)

end Renewal.Families
