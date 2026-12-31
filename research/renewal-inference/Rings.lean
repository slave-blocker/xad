import Families.Path

/-! A separate local witness for ring ambiguity. Sixteen ordinary 1→2
payments can redistribute a carried credit and fifteen other available
credits among sixteen candidate positions. The next solo has all sixteen
as its ring. This is a feasibility test, not a required pattern of use. -/
namespace Renewal.Rings
open Xad

def positions := List.range 16
def swap (j i : Nat) := if i = j then 0 else if i = 0 then j else i

theorem swap_twice (i j : Nat) : swap j (swap j i) = i := by
  by_cases same : i = j
  · subst i; simp [swap]
  by_cases first : i = 0
  · subst i; simp [swap,same]
  · simp [swap,same,first]

theorem swap_index {i j : Nat} (a : j < 16) (b : i < 16) : swap j i < 16 := by
  unfold swap; split
  · decide
  · split <;> assumption

theorem only_carried (i j : Nat) : swap j i = 0 ↔ i = j := by
  unfold swap; repeat' first | omega | split

def item (k slot x : Nat) : Coin := ⟨slot,.serial (k*64 + slot),x⟩
def input (k x i : Nat) := item k (32+i) (if i = 0 then x else 375)
def inventory (k x : Nat) := positions.map (input k x)
def candidate (k x j i : Nat) := item k i (if i = j then x-2 else 111)
def change (k j i : Nat) := item k (16+i) (if i = j then 1 else 263)
def available (k x j : Nat) := positions.map (candidate k x j)

def useInput (k x j i : Nat) : Pick :=
  let c := input k x (swap j i)
  ⟨inventory k x,c,c.tag⟩

def payment (k x j i : Nat) : Payment :=
  ⟨[],[useInput k x j i],[candidate k x j i,change k j i],0,1,0⟩

def withdraw (k x j : Nat) : Pick :=
  let c := candidate k x j j
  ⟨available k x j,c,c.tag⟩

def solo (k x j : Nat) : Payment :=
  ⟨[withdraw k x j],[],[input (k+1) (x-4) 0],x-2,2,0⟩

def standardSheet (i : Nat) : Sheet :=
  .standard [positions.map (32+·)] [i,16+i] 1 0

def soloSheet : Sheet := .cross [⟨positions,32,2,none⟩]

theorem hidden_assignment (k x j i : Nat) :
    ordinary (payment k x j i) = standardSheet i ∧ slots (withdraw k x j) = positions := by
  simp only [ordinary,payment,standardSheet,useInput,withdraw,slots,inventory,available,
    input,item,candidate,change,List.map_cons,List.map_nil,List.map_map,Function.comp_def,
    List.map_id_fun]
  exact ⟨trivial,List.map_id _⟩

theorem debits_unique (k x j : Nat) :
    (positions.map (fun i => (useInput k x j i).stamp)).Nodup := by
  have nd : positions.Nodup := List.nodup_range _
  unfold List.Nodup
  apply List.pairwise_map.mpr
  apply List.Pairwise.imp _ nd
  intro i l diff eq
  simp only [useInput,input,item,Tag.serial.injEq] at eq
  have h := congrArg (swap j) (show swap j i = swap j l by omega)
  rw [swap_twice,swap_twice] at h
  exact diff h

theorem exhausted {j : Nat} (hj : j < 16) (k x : Nat) (c : Coin) (hc : c ∈ inventory k x) :
    ∃ i ∈ positions, (useInput k x j i).source = c := by
  obtain ⟨a,ha,rfl⟩ := List.mem_map.mp hc
  refine ⟨swap j a,List.mem_range.mpr (swap_index hj (List.mem_range.mp ha)),?_⟩
  simp only [useInput,swap_twice]

theorem source {i j : Nat} (pos : i < 16) (choice : j < 16) (k x : Nat) :
    (useInput k x j i).bound ∧ (useInput k x j i).source ∈ inventory k x :=
  let h : input k x (swap j i) ∈ inventory k x := List.mem_map.mpr
    ⟨swap j i,List.mem_range.mpr (swap_index choice pos),rfl⟩
  ⟨⟨h,rfl⟩,h⟩

theorem valid_payment {x j i : Nat} (lo : 5 ≤ x) (hi : x ≤ 375) (hj : j < 16)
    (pos : i < 16) (q k : Nat) :
    Local q [] (inventory k x) (payment k x j i) ∧
    (∀ a ∈ (payment k x j i).outputs, 0 < a.atoms) := by
  obtain ⟨linked,mem⟩ := source pos hj k x
  have cap : 375 ≤ capacity := by decide
  refine ⟨⟨?_,?_,?_,?_,?_,?_,?_,by change 0+1 ≤ 64; decide,by change 2 ≤ 64; decide,
    by change 1 ≤ capacity; decide,Nat.zero_le _,rfl,?_⟩,?_⟩
  · simp [payment,Bound]
  · intro p h; rw [List.mem_singleton.mp h]; exact linked
  · simp [payment,selected]
  · intro c h; rw [List.mem_singleton.mp h]; exact mem
  · simp [payment,selected]
  · intro c h; rw [List.mem_singleton.mp h]
    simp only [payment,selected,List.map_cons,List.map_nil,useInput,input,item]
    split <;> omega
  · simp [payment,candidate,change,item]; repeat' first | omega | split
  · simp only [payment,Payment.inOld,Payment.inNow,Payment.credit,selected,List.map_cons,
      List.map_nil,value,total_cons,total_nil,useInput,input,item,only_carried,candidate,change]
    apply congrArg (· % q)
    split <;> omega
  · simp [payment,candidate,change,item]; repeat' first | omega | split

theorem valid_solo {x j : Nat} (lo : 5 ≤ x) (hi : x ≤ 375) (hj : j < 16) (q k : Nat) :
    Local q (available k x j) [] (solo k x j) ∧
    (withdraw k x j).source ∈ (payment k x j j).outputs ∧
    (withdraw k x j).source.slot = j ∧ (withdraw k x j).source.atoms = x-2 ∧
    (solo k x j).outputs = [input (k+1) (x-4) 0] ∧
    (withdraw k x j).stamp ∉ positions.map (fun i => (useInput k x j i).stamp) := by
  have mem : (withdraw k x j).source ∈ available k x j :=
    List.mem_map.mpr ⟨j,List.mem_range.mpr hj,rfl⟩
  have cap : 375 ≤ capacity := by decide
  have valueIn : (withdraw k x j).source.atoms = x-2 := by simp [withdraw,candidate,item]
  refine ⟨⟨?_,?_,?_,?_,?_,?_,?_,by change 1+0 ≤ 64; decide,by change 1 ≤ 64; decide,
    by change 2 ≤ capacity; decide,by change x-2 ≤ capacity; omega,?_,?_⟩,
    List.mem_cons_self _ _,rfl,valueIn,rfl,?_⟩
  · intro p h; rw [List.mem_singleton.mp h]; exact ⟨mem,rfl⟩
  · simp [solo,Bound]
  · intro c h; rw [List.mem_singleton.mp h]; exact mem
  · simp [solo,selected]
  · intro c h; rw [List.mem_singleton.mp h]; change (withdraw k x j).source.atoms ≤ capacity
    omega
  · simp [solo,selected]
  · intro c h; rw [List.mem_singleton.mp h]; change x-4 ≤ capacity; omega
  · change ((withdraw k x j).source.atoms + 0)%q = (x-2)%q
    rw [valueIn,Nat.add_zero]
  · change ((withdraw k x j).source.atoms + 0 + 0)%q = (x-4+0+2)%q
    apply congrArg (· % q); omega
  · intro clash
    obtain ⟨i,_,same⟩ := List.mem_map.mp clash
    simp only [withdraw,candidate,useInput,input,item,Tag.serial.injEq] at same
    omega

def visible (k x j : Nat) :=
  ((positions.map (payment k x j)).map ordinary,
    Sheet.cross [⟨slots (withdraw k x j),((input (k+1) (x-4) 0).slot),2,none⟩])

def publicPair := (positions.map standardSheet,soloSheet)

theorem same_pair (k x j) : visible k x j = publicPair := by
  have views : (positions.map (payment k x j)).map ordinary = positions.map standardSheet := by
    rw [List.map_map]
    exact List.map_congr_left (fun i _ => (hidden_assignment k x j i).1)
  unfold visible publicPair
  rw [views,(hidden_assignment k x j 0).2]
  rfl

def tags (k x j : Nat) :=
  (withdraw k x j).stamp :: positions.map (fun i => (useInput k x j i).stamp)

theorem tag_range {j : Nat} (hj : j < 16) {k x t} (ht : t ∈ tags k x j) :
    ∃ a, t = .serial a ∧ k*64 ≤ a ∧ a < (k+1)*64 := by
  rcases List.mem_cons.mp ht with rfl | earlier
  · exact ⟨k*64+j,rfl,by omega,by omega⟩
  · obtain ⟨i,hi,rfl⟩ := List.mem_map.mp earlier
    have := swap_index hj (List.mem_range.mp hi)
    exact ⟨k*64+(32+swap j i),rfl,by omega,by omega⟩

structure Stage (q k x j : Nat) : Prop where
  publicData : visible k x j = publicPair
  splits : ∀ i ∈ positions, Local q [] (inventory k x) (payment k x j i) ∧
    (∀ a ∈ (payment k x j i).outputs, 0 < a.atoms)
  assigned : ∀ c ∈ inventory k x, ∃ i ∈ positions, (useInput k x j i).source = c
  ring : ∀ c ∈ available k x j, ∃ i ∈ positions, c ∈ (payment k x j i).outputs
  renewal : Local q (available k x j) [] (solo k x j)
  charged : (withdraw k x j).source ∈ (payment k x j j).outputs
  position : (withdraw k x j).source.slot = j
  amount : (withdraw k x j).source.atoms = x-2
  next : (solo k x j).outputs = [input (k+1) (x-4) 0]
  once : (tags k x j).Nodup

theorem any_position {x j : Nat} (lo : 5 ≤ x) (hi : x ≤ 375) (hj : j < 16) (q k) :
    Stage q k x j := by
  obtain ⟨use,paid,pos,amt,next,fresh⟩ := valid_solo lo hi hj q k
  refine ⟨same_pair k x j,fun _ h => valid_payment lo hi hj (List.mem_range.mp h) q k,
    exhausted hj k x,?_,use,paid,pos,amt,next,
    List.nodup_cons.mpr ⟨fresh,debits_unique k x j⟩⟩
  intro c hc
  obtain ⟨i,mem,rfl⟩ := List.mem_map.mp hc
  exact ⟨i,mem,List.mem_cons_self _ _⟩

def sequence (q : Nat) : Nat → Nat → List (Fin 16) → Prop
  | _, x, [] => 0 < x
  | k, x, j::js => Stage q k x j.val ∧ sequence q (k+1) (x-4) js

def footprint : Nat → Nat → List (Fin 16) → List Tag
  | _, _, [] => []
  | k, x, j::js => tags k x j.val ++ footprint (k+1) (x-4) js

def observation : Nat → Nat → List (Fin 16) → List (List Sheet × Sheet)
  | _, _, [] => []
  | k, x, j::js => visible k x j.val :: observation (k+1) (x-4) js

theorem footprint_lower {k x t} {js : List (Fin 16)} (h : t ∈ footprint k x js) :
    ∃ a, t = .serial a ∧ k*64 ≤ a := by
  induction js generalizing k x with
  | nil => simp [footprint] at h
  | cons j js ih =>
    rw [footprint] at h
    rcases List.mem_append.mp h with head | tail
    · obtain ⟨a,eq,low,_⟩ := tag_range j.isLt head
      exact ⟨a,eq,low⟩
    · obtain ⟨a,eq,low⟩ := ih tail
      exact ⟨a,eq,by omega⟩

/-- All 16 choices at every round are compatible with the same numerical
sheets. This construction presupposes 15 fresh 375-atom credits per round,
no intervening haircut, and one wallet able to use all those inputs. -/
theorem arbitrary_positions (q k x : Nat) (js : List (Fin 16))
    (low : 4*js.length < x) (high : x ≤ 375) :
    sequence q k x js ∧ (footprint k x js).Nodup ∧
      observation k x js = List.replicate js.length publicPair := by
  induction js generalizing k x with
  | nil => exact ⟨low,List.nodup_nil,rfl⟩
  | cons j js ih =>
    rw [List.length_cons] at low
    have first := any_position (by omega : 5 ≤ x) high j.isLt q k
    obtain ⟨valid,once,obs⟩ := ih (k+1) (x-4) (by omega) (by omega)
    rw [sequence,footprint,observation,List.length_cons,List.replicate_succ,obs,first.publicData]
    refine ⟨⟨first,valid⟩,List.pairwise_append.mpr ⟨first.once,once,?_⟩,rfl⟩
    intro a ha b hb eq
    obtain ⟨u,eu,_,up⟩ := tag_range j.isLt ha
    obtain ⟨v,ev,lo⟩ := footprint_lower hb
    have same := Tag.serial.inj (eu.symm.trans (eq.trans ev))
    omega

end Renewal.Rings
