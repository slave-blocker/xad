import Availability.Path

/-! Sixty quiet masters let the initial split mature. Use 345,212
masters with sixteen independent payments each, then seven more
payments. The next 327 master positions reach the first cutoff. -/
namespace Renewal.Availability
open Xad Families

def lead := 60
def busy := 345212
def completed := lead+busy+1

def quiet (log : Families.Log) (day n : Nat) : Nat → Families.Log
  | 0 => log
  | k+1 => quiet log day n k ++ [(visible (day+k+1) n 0,0)]

def schedule : Nat → Families.Log
  | 0 => quiet (logAt 0) 0 0 lead
  | i+1 => schedule i ++ [(visible (lead+i+1) (i*16) 16,0)]

def through := schedule busy ++ [(visible completed (busy*16) 7,0)]
def past (delay : Nat) := quiet through completed count delay

variable {q x i n delay day : Nat} {s : State} {v : Tape} {log : Families.Log}

theorem wait_days (hq : 2^254 ≤ q) (a : Stage q x day n log v s)
    (budget : n ≤ count) (lt : day+i < period) :
    ∃ w t, Stage q x (day+i) n (quiet log day n i) w t := by
  induction i with
  | zero => exact ⟨_,_,a⟩
  | succ i ih =>
    obtain ⟨_,_,b⟩ := ih (by omega)
    exact advance_day hq b (k := 0) lt (by decide) budget

theorem active (hq : 2^254 ≤ q) (lo : 3 ≤ x) (hi : x ≤ 16498) (le : i ≤ busy) :
    ∃ w t, Stage q x (lead+i) (i*16) (schedule i) w t := by
  induction i with
  | zero =>
    obtain ⟨_,_,a⟩ := origin hq lo hi
    exact wait_days hq a (i := lead) (by decide) (by decide)
  | succ i ih =>
    obtain ⟨_,_,b⟩ := ih (by omega)
    have days : lead+i+1 < period := by unfold lead period busy at *; omega
    have payments : i*16+16 ≤ count := by unfold count busy at *; omega
    rw [Nat.succ_mul]
    exact advance_day hq b days (Nat.le_refl _) payments

theorem prefix_exists (hq : 2^254 ≤ q) (lo : 3 ≤ x) (hi : x ≤ 16498) (lt : delay < 327) :
    ∃ v s, Stage q x (completed+delay) count (past delay) v s := by
  obtain ⟨_,_,a⟩ := active hq lo hi (Nat.le_refl busy)
  obtain ⟨_,_,b⟩ := advance_day hq a (k := 7) (by decide) (by decide) (by decide)
  have old : Stage q x completed count through _ _ := b
  exact wait_days hq old (Nat.le_refl _) (by unfold period completed lead busy; omega)

theorem sizes :
    busy*16+7 = count ∧ period-completed = 327 ∧
    period+completed+1 = 690874 ∧ period+completed+327 = 691200 ∧
    (count-1)*16500 + 3637 + 16500 + period*264000 = retainedLimit := by decide

theorem profile (d s n : Nat) :
    (visible d s n).sheets.all soloSheet = true ∧
    (visible d s n).sheets.all Sheet.unquoted = true ∧
    Families.count (visible d s n,0) = n := by
  refine ⟨List.all_eq_true.mpr ?_,List.all_eq_true.mpr ?_,?_⟩
  · intro a ha; obtain ⟨_,_,rfl⟩ := List.mem_map.mp ha; rfl
  · intro a ha; obtain ⟨_,_,rfl⟩ := List.mem_map.mp ha; rfl
  · suffices ∀ js : List Nat, total Sheet.old (js.map sheet) = js.length by
      exact (this (List.range' s n)).trans (List.length_range' _ _ _)
    intro js
    induction js with
    | nil => rfl
    | cons _ js ih =>
      change 1 + total Sheet.old (js.map sheet) = js.length+1
      omega

def Shape (log : Families.Log) (d n : Nat) :=
  log.length = period+d ∧ total Families.count log = n ∧ soloLog log = true ∧
  ∀ a ∈ log, a.1.sheets.all Sheet.unquoted = true

theorem add_shape (h : Shape log day n) (k) :
    Shape (log ++ [(visible (day+1) n k,0)]) (day+1) (n+k) := by
  obtain ⟨len,old,one,plain⟩ := h
  obtain ⟨solo,uncapped,total⟩ := profile (day+1) n k
  refine ⟨by simp [len,Nat.add_assoc],by rw [total_append,total_cons,total_nil,total,old,Nat.add_zero],
    ?_,?_⟩
  · simp [soloLog,List.all_append,solo] at one ⊢
    exact one
  · intro a ha
    rcases List.mem_append.mp ha with pre | last
    · exact plain a pre
    · rw [List.mem_singleton.mp last]; exact uncapped

theorem quiet_shape (h : Shape log day n) (k) : Shape (quiet log day n k) (day+k) n := by
  induction k with
  | zero => exact h
  | succ k ih => exact add_shape ih 0

theorem scheduled_shape (i : Nat) : Shape (schedule i) (lead+i) (i*16) := by
  induction i with
  | zero =>
    obtain ⟨size,no,desc⟩ := Families.profile 0
    have initial : Shape (logAt 0) 0 0 :=
      ⟨by rw [size]; decide,no,solo_example 0,fun a ha => (desc a ha).1⟩
    exact quiet_shape initial lead
  | succ i ih =>
    rw [Nat.succ_mul]
    exact add_shape ih 16

theorem prefix_shape (delay : Nat) : Shape (past delay) (completed+delay) count :=
  quiet_shape (add_shape (scheduled_shape busy) 7) delay

end Renewal.Availability
