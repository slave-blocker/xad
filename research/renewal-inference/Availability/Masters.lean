import Availability.Rows

/-! A master can contain multiple separate one-input transactions.
Every payment in this construction is checked individually. There is
no joint proof, payment, group signature or cooperation condition. -/
namespace Renewal.Availability
open Xad Families
open OrdinalSerial (Frame materialize)

def mark (j : Nat) := Tag.serial (key j)

theorem mark_injective {i j : Nat} (eq : mark i = mark j) : i = j := by
  have same := Tag.serial.inj eq
  rcases Nat.lt_trichotomy i j with lt | same | gt
  · have := key_strict lt; omega
  · exact same
  · have := key_strict gt; omega

def paid (x n : Nat) := if n = 0 then 0 else x+(n-1)*16500

theorem paid_step (x j : Nat) : grossAt x j + paid x j = paid x (j+1) := by
  unfold grossAt paid; split <;> simp only [Nat.succ_ne_zero,if_false] <;> omega

/-- Exact quotient and remainder distribution for the 16 paid-checkpoint
miner shares, with any one-atom surplus assigned to the first slots. -/
def wage (n i : Nat) := (264000 + 2*n)/16 + if i < (264000 + 2*n)%16 then 1 else 0
def mint (day n : Nat) :=
  (List.range 16).map fun i => coin 1 (16*day+i) (wage n i)

theorem wages (day n : Nat) (size : n ≤ 16) :
    value (mint day n) = 264000 + 2*n := by
  have all : (List.range 17).all (fun k =>
      decide (total (wage k) (List.range 16) = 264000+2*k)) = true := by decide
  unfold mint value
  rw [total_map]
  exact of_decide_eq_true (List.all_eq_true.mp all n (List.mem_range.mpr (by omega)))

def master (x day start n : Nat) :=
  frame (period+day) ((List.range' start n).map (spend x)) (mint day n)
def sheets (start n : Nat) := (List.range' start n).map sheet
def visible (day start n : Nat) : Notice :=
  ⟨period+day,sheets start n,(mint day n).map rewardView,[],0⟩

theorem project (x day start n) :
    notice (master x day start n) (sheets start n) = visible day start n := rfl

theorem tags (x day start n) : (master x day start n).tags = (List.range' start n).map mark := by
  suffices ∀ js : List Nat,
      let a := collect (js.map (spend x))
      stamps (a.old ++ a.current) = js.map mark from this _
  intro js
  induction js with
  | nil => rfl
  | cons j js ih =>
    change mark j :: stamps ((collect (js.map (spend x))).old ++ (collect (js.map (spend x))).current) =
      mark j :: js.map mark
    rw [show stamps _ = _ from ih]

theorem totals (x day start n : Nat) :
    (master x day start n).batch.moved + paid x start = paid x (start+n) ∧
    (master x day start n).batch.fee = 2*n ∧ (master x day start n).batch.burn = 0 := by
  induction n generalizing start with
  | zero => simp [master,frame,Frame.batch,collect,emptyPayment]
  | succ n ih =>
    obtain ⟨money,cost,burn⟩ := ih (start+1)
    have h := paid_step x start
    simp only [master,frame,Frame.batch,List.range'_succ,List.map_cons,collect,join,spend] at *
    rw [show start+(n+1) = start+1+n by omega]
    omega

theorem summary_list {q x : Nat} {s : State} {v : Tape} {js : List Nat}
    (all : ∀ j ∈ js, Entry q x j v s) :
    Summary v.prior.table v.now.table (collect (js.map (spend x))) (js.map sheet) ∧
    (incoming v.prior.table (js.map sheet)).hi ≤ js.length*16500 := by
  induction js with
  | nil => exact ⟨⟨rfl,rfl,rfl,rfl,Range.point _,.nil⟩,Nat.le_refl _⟩
  | cons j js ih =>
    have head := all j (by simp)
    have h := head.line
    obtain ⟨e,cap⟩ := ih (fun i hi => all i (by simp [hi]))
    refine ⟨⟨by simp only [List.map_cons,total_cons,collect,join,List.length_append,h.old,e.old],
      by simp only [List.map_cons,total_cons,collect,join,List.length_append,h.current,e.current],
      by simp only [List.map_cons,total_cons,collect,join,h.fee,e.fee],
      by simp only [List.map_cons,total_cons,collect,join,h.burn,e.burn],
      h.gross.add e.gross,h.outputs.append e.outputs⟩,?_⟩
    simp only [List.map_cons,List.length_cons,incoming,Range.add,Nat.succ_mul]
    have := head.ceiling
    omega

inductive Separate (s : State) : List Payment → List Sheet → Prop
  | nil : Separate s [] []
  | cons {p a ps ss} : Describes s [p] [a] → soloSheet a = true → Separate s ps ss →
      Separate s (p :: ps) (a :: ss)

theorem separate {q x : Nat} {s : State} {v : Tape} {js : List Nat}
    (all : ∀ j ∈ js, Entry q x j v s) :
    Separate s (js.map (spend x)) (js.map sheet) := by
  induction js with
  | nil => exact .nil
  | cons j js ih =>
    exact .cons (all j (by simp)).desc rfl (ih (fun i hi => all i (by simp [hi])))

structure OpenAt (x start : Nat) (v : Tape) (s : State) : Prop where
  track : Tracks v s
  available : InventoryAt x s
  small : Narrow v.prior.table
  low : 3 ≤ x
  high : x ≤ 16498
  fresh : ∀ j, start ≤ j → mark j ∉ s.marks

variable {q x day start n : Nat} {v : Tape} {s : State}

theorem reports (hq : 2^254 ≤ q) (openState : OpenAt x start v s)
    (room : start+n ≤ count+1) (day : Nat) :
    Report q v s (master x day start n) (sheets start n) ∧
    Separate s (master x day start n).payments (sheets start n) ∧
    (incoming v.prior.table (sheets start n)).hi ≤ n*16500 := by
  have all : ∀ j ∈ List.range' start n, Entry q x j v s := by
    intro j hj
    have := List.mem_range'_1.mp hj
    exact facts q openState.low openState.high openState.available (by omega)
      openState.track openState.small
  obtain ⟨info,cap⟩ := summary_list all
  rw [List.length_range'] at cap
  have proof : ∀ a ∈ (master x day start n).payments,
      Local q s.prior.issued s.current.issued a := by
    intro a ha
    obtain ⟨j,hj,rfl⟩ := List.mem_map.mp ha
    exact (all j hj).proof
  have burn := (totals x day start n).2.2
  refine ⟨⟨block_balance hq proof,?_,?_,by rw [burn]; omega,by rw [burn]; omega,info,
    fun _ => proof⟩,separate all,cap⟩
  · rw [tags]
    unfold List.Nodup
    apply List.pairwise_map.mpr
    exact List.Pairwise.imp (fun ne eq => ne (mark_injective eq)) (List.nodup_range' _ _ _)
  · rw [tags]
    intro t ht
    obtain ⟨j,hj,rfl⟩ := List.mem_map.mp ht
    exact openState.fresh _ (List.mem_range'_1.mp hj).1

end Renewal.Availability
