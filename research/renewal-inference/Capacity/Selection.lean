import Capacity.Room

/-! A fixed catalog of mature ordinary IDs in the previous period.
The two disjoint lists follow the wallet's preferred and fallback kinds.
Sorting the chosen IDs does not affect the price or the solo checks. -/
namespace Renewal.Capacity
open Xad Reservation

def slotPrice (g : Nat) (t : Table) (k : Nat) := cutAmount g (lookup k t).hi

def ringPrice (g : Nat) (t : Table) (ids : List Nat) := cutAmount g (row t ids).hi

theorem ring_bound (g : Nat) (t : Table) (ids : List Nat) (budget : Nat) :
    ringPrice g t ids ≤ budget ↔ ∀ i ∈ ids, slotPrice g t i ≤ budget := by
  induction ids with
  | nil => simp [ringPrice,row,Range.empty,cutAmount]
  | cons i ids ih =>
    unfold ringPrice at *
    simp only [row,Range.hull,←max_price,Nat.max_le,ih,List.forall_mem_cons,slotPrice]

theorem member_bound {g : Nat} {t : Table} {ids : List Nat} {i : Nat} (mem : i ∈ ids) :
    slotPrice g t i ≤ ringPrice g t ids :=
  (ring_bound g t ids _).mp (Nat.le_refl _) i mem

theorem price_permutation {ids js : List Nat} (perm : ids.Perm js) (g : Nat) (t : Table) :
    ringPrice g t ids = ringPrice g t js := by
  apply Nat.le_antisymm
  · rw [ring_bound]
    exact fun _ h => member_bound (perm.mem_iff.mp h)
  · rw [ring_bound]
    exact fun _ h => member_bound (perm.mem_iff.mpr h)

structure Roster where
  gross : Nat
  table : Table
  real : Nat
  same : List Nat
  other : List Nat
  dest : Nat
  fee : Nat

namespace Roster

def all (r : Roster) := r.real :: (r.same ++ r.other)

def priced (r : Roster) := r.table.map (price r.gross)

def solo (r : Roster) (ids : List Nat) : Sheet :=
  .cross [⟨ids,r.dest,r.fee,none⟩]

def charge (r : Roster) (ids : List Nat) := (incoming r.priced [r.solo ids]).hi

/-- A prefiltered catalog. The caller supplies eligibility, same-kind
classification and funding. This checks only their public projections. -/
structure Valid (r : Roster) : Prop where
  distinct : r.all.Nodup
  records : ∀ i ∈ r.all, reference r.priced i = true
  minimum : 2 ≤ r.fee
  viable : r.fee < slotPrice r.gross r.table r.real

def safe (r : Roster) (budget : Nat) (i : Nat) :=
  decide (slotPrice r.gross r.table i ≤ budget)

def passes (r : Roster) (c : Context) (used : Nat) (ids : List Nat) :=
  r.real ∈ ids ∧ solos r.priced (r.solo ids) = true ∧ c.fits (used + r.charge ids)

variable {r : Roster} {c : Context} {used : Nat} {ids js : List Nat}

theorem charge_eq (r : Roster) (ids : List Nat) :
    r.charge ids = ringPrice r.gross r.table ids :=
  solo_price (a := ⟨ids,r.dest,r.fee,none⟩) rfl r.gross r.table

theorem passes_iff (ok : r.Valid) (subset : ids ⊆ r.all) :
    r.passes c used ids ↔
      r.real ∈ ids ∧ ids.length = 16 ∧ ids.Nodup ∧
        ∀ i ∈ ids, r.safe (c.room - used) i = true := by
  by_cases mem : r.real ∈ ids
  · have bigger := Nat.lt_of_lt_of_le ok.viable (member_bound (g := r.gross) (t := r.table) mem)
    have enough : r.fee < (row r.priced ids).hi := by
      rw [priced,ring_price]
      exact bigger
    have refs : ids.all (reference r.priced) = true :=
      List.all_eq_true.mpr (fun k h => ok.records k (subset h))
    have valid : solos r.priced (r.solo ids) = true ↔ ids.length = 16 ∧ ids.Nodup := by
      simp [solos,solo,ok.minimum,refs,enough]
    have positive : 0 < ringPrice r.gross r.table ids := Nat.lt_of_le_of_lt (Nat.zero_le _) bigger
    rw [passes,valid,charge_eq,additional_gate positive,ring_bound]
    simp [safe,and_assoc]
  · simp [passes,mem]

theorem passes_permutation (ok : r.Valid) (subset : ids ⊆ r.all) (perm : ids.Perm js) :
    r.passes c used ids ↔ r.passes c used js := by
  have sub : js ⊆ r.all := fun _ h => subset (perm.mem_iff.mpr h)
  rw [passes_iff ok subset,passes_iff ok sub,perm.length_eq,perm.nodup_iff]
  simp only [perm.mem_iff]

end Roster

/-- Cardinality comparison even if the subset is in another order. -/
theorem subset_length {xs ys : List Nat} (unique : xs.Nodup) (sub : xs ⊆ ys) :
    xs.length ≤ ys.length := by
  induction xs generalizing ys with
  | nil => simp
  | cons i xs ih =>
    obtain ⟨outside,distinct⟩ := List.nodup_cons.mp unique
    have found : i ∈ ys := sub (by simp)
    have tail : xs ⊆ ys.erase i := by
      intro j hj
      have ne : j ≠ i := fun eq => outside (eq ▸ hj)
      exact (List.mem_erase_of_ne ne).mpr (sub (by simp [hj]))
    have n := ih distinct tail
    rw [List.length_erase_of_mem found] at n
    have nz : 0 < ys.length := List.length_pos_of_mem found
    simp only [List.length_cons]
    omega

def Pick (ok : Nat → Bool) (k : Nat) (xs ys : List Nat) : Prop :=
  ys.Sublist xs ∧ ys.length = k ∧ ∀ i ∈ ys, ok i = true

theorem pick_iff (ok : Nat → Bool) (k : Nat) (xs : List Nat) :
    (∃ ys, Pick ok k xs ys) ↔ k ≤ (xs.filter ok).length := by
  constructor
  · rintro ⟨ys,sub,size,good⟩
    have h := (sub.filter ok).length_le
    rw [List.filter_eq_self.mpr good,size] at h
    exact h
  · intro enough
    have sub := List.take_sublist k (xs.filter ok)
    refine ⟨_,sub.trans (List.filter_sublist xs),?_,?_⟩
    · simp [Nat.min_eq_left enough]
    · exact fun _ h => (List.mem_filter.mp (sub.subset h)).2

namespace Roster

def first (r : Roster) := min 15 r.same.length
def fallback (r : Roster) := 15 - r.first

def anyRing (r : Roster) (c : Context) (used : Nat) : Prop :=
  ∃ ids, ids ⊆ r.all ∧ r.passes c used ids

/-- Ranks are sorted within each category. passes_permutation removes
the final sort by output ID. This is existence in the support of the
selector, without assuming that a random draw finds the witness. -/
def walletRing (r : Roster) (c : Context) (used : Nat) : Prop :=
  ∃ xs ys, xs.Sublist r.same ∧ xs.length = r.first ∧
    ys.Sublist r.other ∧ ys.length = r.fallback ∧ r.passes c used (r.real :: (xs ++ ys))

variable {r : Roster} {c : Context} {used : Nat}

theorem any_iff (ok : r.Valid) :
    r.anyRing c used ↔
      r.safe (c.room - used) r.real = true ∧
        15 ≤ (r.same.filter (r.safe (c.room - used))).length +
          (r.other.filter (r.safe (c.room - used))).length := by
  constructor
  · rintro ⟨ids,sub,pass⟩
    obtain ⟨mem,len,nd,each⟩ := (passes_iff ok sub).mp pass
    have real := each _ mem
    have small : ids ⊆ r.all.filter (r.safe (c.room - used)) :=
      fun i h => List.mem_filter.mpr ⟨sub h,each i h⟩
    have n := subset_length nd small
    simp [all,real,len,List.filter_append] at n
    exact ⟨real,by omega⟩
  · rintro ⟨real,n⟩
    have enough : 15 ≤ ((r.same ++ r.other).filter (r.safe (c.room - used))).length := by
      simpa [List.filter_append] using n
    obtain ⟨ids,sub,len,each⟩ := (pick_iff _ _ _).mpr enough
    have whole := sub.cons₂ r.real
    refine ⟨_,whole.subset,(passes_iff ok whole.subset).mpr ?_⟩
    exact ⟨by simp, by simp [len], ok.distinct.sublist whole,
      List.forall_mem_cons.mpr ⟨real,each⟩⟩

theorem wallet_iff (ok : r.Valid) :
    r.walletRing c used ↔
      r.safe (c.room - used) r.real = true ∧
        r.first ≤ (r.same.filter (r.safe (c.room - used))).length ∧
        r.fallback ≤ (r.other.filter (r.safe (c.room - used))).length := by
  rw [←pick_iff,←pick_iff]
  constructor
  · rintro ⟨xs,ys,subx,lenx,suby,leny,pass⟩
    have whole := (subx.append suby).cons₂ r.real
    have each := ((passes_iff ok whole.subset).mp pass).2.2.2
    simp only [List.forall_mem_cons,List.forall_mem_append] at each
    exact ⟨each.1,⟨xs,subx,lenx,each.2.1⟩,⟨ys,suby,leny,each.2.2⟩⟩
  · rintro ⟨real,⟨xs,subx,lenx,eachx⟩,⟨ys,suby,leny,eachy⟩⟩
    have whole := (subx.append suby).cons₂ r.real
    refine ⟨xs,ys,subx,lenx,suby,leny,(passes_iff ok whole.subset).mpr
      ⟨by simp,?_,ok.distinct.sublist whole,?_⟩⟩
    · simp only [List.length_cons,List.length_append,lenx,leny,fallback,first]
      omega
    · simp only [List.forall_mem_cons,List.forall_mem_append]
      exact ⟨real,eachx,eachy⟩

theorem wallet_implies_any (h : r.walletRing c used) : r.anyRing c used := by
  obtain ⟨xs,ys,subx,_,suby,_,pass⟩ := h
  exact ⟨_,((subx.append suby).cons₂ r.real).subset,pass⟩

/-- If a fitting ring exists, the preference can lose it exactly when
too few preferred decoys fit. A shortfall in fallback alone is impossible. -/
theorem preference_loss (ok : r.Valid) (possible : r.anyRing c used) :
    ¬r.walletRing c used ↔
      (r.same.filter (r.safe (c.room - used))).length < r.first := by
  obtain ⟨real,enough⟩ := (any_iff ok).mp possible
  have upper := (List.filter_sublist (p := r.safe (c.room - used)) r.same).length_le
  rw [wallet_iff ok]
  simp only [real,true_and,fallback,first]
  omega

end Roster

end Renewal.Capacity
