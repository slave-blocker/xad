import SoloOnly

/-! Recover the complete inventory of early reward slots in the
integer history. Only one reward is spent in the first period. -/
namespace Renewal.Availability
open Xad Families
open OrdinalSerial (materialize Frame)

def shareAt (j : Nat) := coin 0 j 16500

def Early (i : Nat) (s : State) :=
  ∀ j, 16 ≤ j → j < 16*(i+1) → shareAt j ∈ s.current.issued

theorem member {j : Nat} (i : Nat) (lo : 16*i ≤ j) (hi : j < 16*(i+1)) :
    shareAt j ∈ minted 0 i 0 := by
  by_cases eq : j = 16*i
  · subst j
    exact List.mem_cons_self _ _
  · refine List.mem_cons.mpr (.inr (List.mem_map.mpr ⟨j-16*i,?_,?_⟩))
    · rw [List.mem_range'_1]; omega
    · change coin 0 (16*i+(j-16*i)) 16500 = coin 0 j 16500
      rw [Nat.add_sub_of_le lo]

theorem rich_fill {q i : Nat} (hq : 2^254 ≤ q) (lt : i < period) :
    ∃ v s, Path q (paidLog 0 i) v s ∧ InPeriod 0 i emptyStock [] v s ∧ Early i s := by
  induction i with
  | zero =>
    have empty : Empty 0 start initial := ⟨rfl,rfl,rfl,rfl,rfl⟩
    exact ⟨_,_,origin q,empty.begin_period (Small.empty _),by intro j lo hi; omega⟩
  | succ i ih =>
    obtain ⟨v,s,path,old,h⟩ := ih (by omega)
    obtain ⟨later,facts⟩ := fill_next hq path old lt
    refine ⟨_,_,later,facts,?_⟩
    intro j low high
    have no : ¬ (materialize s (passive 0 (i+1))).master.seal :=
      unsealed 0 (by omega : 0 < i+1) lt
    simp only [advance,if_neg no]
    change shareAt j ∈ s.current.issued ++ (minted 0 (i+1) 0 ++ [])
    rw [List.append_nil]
    rcases Nat.lt_or_ge j (16*(i+1)) with before | here
    · exact List.mem_append.mpr (.inl (h j low before))
    · exact List.mem_append.mpr (.inr (member _ here high))

/-- The extra atom credited to the final miner is at slot 16*P.
Rings below use earlier shares or the first split receipt. -/
def Narrow (t : Table) :=
  ∀ a ∈ t, a.slot < 16*period → a.span.hi ≤ 16500

theorem narrow_lookup {t : Table} (h : Narrow t) {i : Nat} (lt : i < 16*period) :
    (lookup i t).hi ≤ 16500 := by
  induction t with
  | nil => exact Nat.zero_le _
  | cons r t ih =>
    have tail := ih (fun a ha => h a (by simp [ha]))
    rw [lookup]
    split
    · next eq => exact Nat.max_le.mpr ⟨h r (by simp) (eq.symm ▸ lt),tail⟩
    · exact tail

theorem narrow_row {t : Table} (h : Narrow t) {ids : List Nat}
    (lt : ∀ i ∈ ids, i < 16*period) : (row t ids).hi ≤ 16500 := by
  induction ids with
  | nil => exact Nat.zero_le _
  | cons i l ih =>
    exact Nat.max_le.mpr ⟨narrow_lookup h (lt i (by simp)),ih (fun j hj => lt j (by simp [hj]))⟩

theorem narrow_append {t u : Table} (left : Narrow t) (right : Narrow u) : Narrow (t ++ u) := by
  intro r hr
  exact (List.mem_append.mp hr).elim (left r) (right r)

theorem narrow_after {v : Tape} (h : Small 16500 v.now.table) : Narrow (install v splitNotice).prior.table := by
  have yes : splitNotice.seal = true := by decide
  simp only [install,if_pos yes,Catalog.reduce]
  intro r hr
  obtain ⟨a,ha,rfl⟩ := List.mem_map.mp hr
  refine fun lo => Nat.le_trans (OrdinalSerial.cut_subset _ _) ?_
  have step : Narrow (newAfter v splitNotice).table := by
    apply narrow_append (fun z hz _ => h z hz)
    change Narrow (issueRecords v splitNotice)
    simp only [issueRecords,splitNotice,additions,List.append_nil,award_records]
    apply narrow_append
    · intro z hz _
      simp only [initialSheet,Sheet.outputs,List.mem_map] at hz
      obtain ⟨w,hw,rfl⟩ := hz
      obtain ⟨i,_,rfl⟩ := List.mem_map.mp hw
      have rwid := h.row ((sourceRow 0).map Coin.slot)
      simp only [limited,Range.clip,Range.sub,Range.exact,estimate,Range.add,
        if_neg (by decide : [0,1].length ≠ 1)]
      omega
    · intro z hz lz
      obtain ⟨c,hc,rfl⟩ := List.mem_map.mp hz
      rcases List.mem_cons.mp hc with rfl | rest
      · exact False.elim (Nat.lt_irrefl _ lz)
      · obtain ⟨_,_,rfl⟩ := List.mem_map.mp rest
        exact Nat.le_refl _
  exact step a ha lo

structure InventoryAt (x : Nat) (s : State) : Prop where
  payment : coin 0 0 x ∈ s.prior.issued
  shares : ∀ j, 16 ≤ j → j < 16*period → shareAt j ∈ s.prior.issued

theorem first_period {q x : Nat} (hq : 2^254 ≤ q) (low : 0 < x) (hi : x ≤ 16498) :
    ∃ v s, Path q (logAt 0) v s ∧ Empty 1 v s ∧ InventoryAt x s ∧
      Narrow v.prior.table ∧ s.marks = [.serial 16] := by
  obtain ⟨v,s,path,w,all⟩ := rich_fill hq last_in
  have c := initial_close hq path w low hi
  obtain ⟨later,b⟩ := close hq path w c
  have cut : (materialize s (firstFrame x)).master.seal := seal_day 0
  have small := Nat.le_trans (c.checks.gross_exact path.track).2 (c.price w)
  refine ⟨_,_,later,b.empty,⟨b.receipt,?_⟩,?_,?_⟩
  · intro j lj hj
    have issued := all j lj (by rw [last_end]; exact hj)
    simp only [advance,if_pos cut,roll,retain small]
    exact List.mem_append.mpr (.inl issued)
  · rw [show notice (firstFrame x) [initialSheet] = splitNotice from rfl]
    exact narrow_after (v := v) w.table
  · simp only [advance,if_pos cut,State.marks,w.recent,List.nil_append,List.append_nil]
    rfl

end Renewal.Availability
