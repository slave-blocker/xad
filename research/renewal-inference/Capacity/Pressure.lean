import Capacity.Trees

/-! Relate the sum of separate limits to a sequence of public charges.
The list tracks only the receipts of interest. Unrelated transfers and
renewals may be interleaved freely. No bound on their frequency is used. -/
namespace Renewal.Capacity.Pressure
open Xad Reservation Branching

/-- Per-transaction projections read only the ring and the public table.
A checked v15 cross-sheet has exactly one plain member. -/
def quote (t : Table) : Sheet → Nat
  | .cross [a] => (row t a.ring).hi
  | _ => 0

theorem block_sum {t : Table} {ss : List Sheet} (valid : ss.all (solos t) = true) :
    (incoming t ss).hi = total (quote t) ss := by
  induction ss with
  | nil => rfl
  | cons s ss ih =>
    simp only [List.all_cons,Bool.and_eq_true] at valid
    obtain ⟨head,tail⟩ := valid
    simp only [incoming,Range.add,ih tail,total_cons]
    cases s with
    | standard => rfl
    | cross as =>
      cases as with
      | nil => simp [solos] at head
      | cons a rest =>
        cases rest with
        | cons => simp [solos] at head
        | nil =>
          have plain : a.offer = none := by
            simp [solos] at head
            exact head.1.1.1
          simp [Sheet.imports,sumInputs,RenewalInput.gross,plain,Range.add,Range.exact,quote]

theorem master_sum {v : Book} {b : Notice} {e : Nat} (ok : Check v b e) :
    (header v b).moved = total (quote v.prior.table) b.sheets := block_sum ok.1

def required (g : Nat) (xs : List Claim) := total (fun x => cutAmount g x.limit) xs

/-- Identify the subset of old receipts renewed in a block. Each
selected receipt uses a different sheet occurrence. Tables already
include the actual conversion. The association to a real slot is a
witness, not information supplied to the public evaluator. -/
inductive Billed (g : Nat) (t : Table) : List Sheet → List Claim → Prop
  | nil : Billed g t [] []
  | skip {ss xs} (s : Sheet) (tail : Billed g t ss xs) :
      Billed g t (s::ss) xs
  | take {ss xs} {a : RenewalInput} {x : Claim} {i : Nat}
      (plain : a.offer = none) (member : i ∈ a.ring)
      (source : cutAmount g x.limit = (lookup i t).hi)
      (tail : Billed g t ss xs) : Billed g t (.cross [a] :: ss) (x::xs)

variable {g : Nat} {xs ys : List Claim} {t : Table} {ss : List Sheet}

theorem one_block (link : Billed g t ss xs) :
    required g xs ≤ (incoming t ss).hi := by
  induction link with
  | nil => exact Nat.le_refl _
  | skip _ _ tail =>
    simp only [incoming,Range.add]
    omega
  | @take ss xs a x i plain mem source _ tail =>
    have le : (lookup i t).hi ≤ (row t a.ring).hi := by
      simpa [slotPrice,ringPrice,cutAmount] using member_bound (g := 0) (t := t) mem
    rw [required,total_cons,source]
    simp only [incoming,Range.add,Sheet.imports,sumInputs,Range.exact,RenewalInput.gross,
      plain,Nat.add_zero]
    exact Nat.add_le_add le tail

/-- A prefix of checked, burn-free notices, with the selected subset
of receipts in chronological order across any number of masters. -/
inductive Tracked (g : Nat) (opening : Book) :
    Book → Nat → Nat → Nat → Nat → List Claim → Prop
  | start (empty : opening.pools.current = 0) (clear : opening.active = false) :
      Tracked g opening opening 0 0 0 0 []
  | extend {v : Book} {m p d n : Nat} {xs ys : List Claim} {b : Notice} {e : Nat}
      (earlier : Tracked g opening v m p d n xs)
      (ok : Check v b e) (clean : b.burn = 0) (inside : ¬(header v b).seal)
      (link : Billed g v.prior.table b.sheets ys) :
      Tracked g opening (post v b) (m + subsidy b.height) (p + b.extra)
        (d + reserved v b) (n + V15.paid b) (xs ++ ys)

variable {opening v : Book} {m p d n e : Nat} {b : Notice}

theorem prefix_bound (tr : Tracked g opening v m p d n xs) :
    V15.Prefix opening v m p d n ∧ required g xs ≤ d := by
  induction tr with
  | start empty clear => exact ⟨.begin empty clear,Nat.le_refl _⟩
  | extend _ ok clean inside link ih =>
    refine ⟨.extend ih.1 ok clean inside,?_⟩
    rw [required,total_append]
    exact Nat.add_le_add ih.2 (one_block link)

/-- The last notice may be at the seal or earlier. Receipts may be
scheduled in any order and across any number of masters. -/
def Scheduled (g : Nat) (opening : Book) (receipts : List Claim) : Prop :=
  ∃ v m p d n xs ys b e, Tracked g opening v m p d n xs ∧ Check v b e ∧
    b.burn = 0 ∧ Billed g v.prior.table b.sheets ys ∧ receipts.Perm (xs ++ ys)

theorem scheduled_bound (run : Scheduled g opening xs)
    (edge : opening.pools.tip % period = 0) :
    required g xs ≤ opening.pools.prior ∧
    required g xs ≤ (if opening.pools.tip < 2*period then 91136087137 else 180300887137) := by
  obtain ⟨v,m,p,d,n,as,bs,b,e,tr,ok,clean,link,order⟩ := run
  obtain ⟨earlier,early⟩ := prefix_bound tr
  have charged : required g xs ≤ d + reserved v b := by
    rw [required,rearrange _ order,total_append]
    exact Nat.add_le_add early (one_block link)
  by_cases positive : 0 < d + reserved v b
  · have remaining := (period_budget earlier ok clean positive).1
    refine ⟨Nat.le_trans charged remaining,?_⟩
    split
    · rename_i h
      have := initial_period_budget earlier ok clean positive edge h
      omega
    · rename_i h
      have := tail_period_budget earlier ok clean positive edge (Nat.le_of_not_lt h)
      omega
  · omega

theorem unreduced (same : g ≤ retainedLimit) (xs : List Claim) :
    required g xs = limits xs := by
  simp [required,limits,cutAmount,same]

theorem no_early_schedule (same : g ≤ retainedLimit)
    (edge : opening.pools.tip % period = 0) (early : opening.pools.tip < 2*period)
    (large : 91136087137 < limits xs) : ¬Scheduled g opening xs := by
  intro run
  have h := (scheduled_bound run edge).2
  rw [unreduced same,if_pos early] at h
  omega

/-- A rate bound on the number of receipts, with the charge floor
made explicit. Neither a per-user quota nor a wall-clock rate. -/
theorem count_bound {floor : Nat} (positive : 0 < floor)
    (each : ∀ x ∈ xs, floor ≤ cutAmount g x.limit)
    (run : Scheduled g opening xs) (edge : opening.pools.tip % period = 0) :
    xs.length ≤ min opening.pools.prior
      (if opening.pools.tip < 2*period then 91136087137 else 180300887137) / floor := by
  have lower : xs.length * floor ≤ required g xs :=
    total_minimum (k := floor) (xs := xs) (v := fun x : Claim => cutAmount g x.limit) each
  rw [Nat.le_div_iff_mul_le positive]
  exact Nat.le_trans lower (Nat.le_min.mpr (scheduled_bound run edge))

def perfect : Nat → Tree
  | 0 => .leaf
  | k+1 => .fork (perfect k) (perfect k)

theorem replicate_sum (a b : Nat) (x : Claim) :
    List.replicate (a+b) x = List.replicate a x ++ List.replicate b x := by
  induction a with
  | zero => simp
  | succ a ih => rw [Nat.succ_add,List.replicate_succ,List.replicate_succ,ih,List.cons_append]

/-- Every leaf receives the same private amount. The root includes
all 2^k - 1 ordinary fees. Each level lowers the common upper by one. -/
theorem equal_split {a u : Nat} (k value : Nat) (ready : 3 ≤ value)
    (cash : a+1 = (value+1)*2^k) (covered : a ≤ u) (cap : u ≤ capacity) :
    Tree.Plan (perfect k) a u (List.replicate (2^k) ⟨value,u-k⟩) := by
  induction k generalizing a u with
  | zero =>
    simp only [Nat.pow_zero,Nat.mul_one] at cash
    have same : a = value := by omega
    subst a
    exact .tip ready covered cap
  | succ k ih =>
    rw [Nat.pow_succ,←Nat.mul_assoc] at cash
    let x := (value+1)*2^k-1
    have split : a = x+x+1 := by simp only [x]; omega
    have part := ih (a := x) (u := u-1) (by simp only [x]; omega) (by omega) (by omega)
    rw [perfect,Nat.pow_succ,Nat.mul_two,replicate_sum,
      show u-(k+1) = u-1-k by omega]
    exact .split covered cap (Nat.le_refl 1) split (by omega) (by omega) part part

def sixteen := List.replicate 16 (Claim.mk 625000000 10000000011)
def thirtyTwo := List.replicate 32 (Claim.mk 312500000 10000000026)

theorem equal_examples :
    Tree.Plan (perfect 4) 10000000015 10000000015 sixteen ∧
    Tree.Plan (perfect 5) 10000000031 10000000031 thirtyTwo ∧
    money sixteen = 10000000000 ∧ limits sixteen = 160000000176 ∧
    money thirtyTwo = 10000000000 ∧ limits thirtyTwo = 320000000832 := by
  exact ⟨equal_split 4 625000000 (by decide) (by decide) (by decide) (by decide),
         equal_split 5 312500000 (by decide) (by decide) (by decide) (by decide),
         by decide⟩

/-- All sixteen positions are individually far above the renewal fee.
In the first renewal window their separate ceilings alone exceed
the entire post-subsidy room even before considering checkpoint awards. -/
theorem sixteen_too_many (same : g ≤ retainedLimit)
    (edge : opening.pools.tip % period = 0) (early : opening.pools.tip < 2*period) :
    (∃ f, History [⟨10000000015,10000000015⟩] sixteen f ∧ f.fees = 15) ∧
    (∀ y ∈ sixteen, 3 ≤ y.atoms) ∧ ¬Scheduled g opening sixteen := by
  have plan := equal_examples.1
  obtain ⟨f,run,_⟩ := Tree.plan_history plan
  have eq := (history_totals run).1
  rw [equal_examples.2.2.1,show money [⟨10000000015,10000000015⟩] = 10000000015 by decide] at eq
  exact ⟨⟨_,run,by omega⟩,(Tree.plan_size plan).2.1,
     no_early_schedule same edge early (by decide)⟩

theorem thirty_two_too_many (same : g ≤ retainedLimit)
    (edge : opening.pools.tip % period = 0) :
    (∀ y ∈ thirtyTwo, 3 ≤ y.atoms) ∧ ¬Scheduled g opening thirtyTwo := by
  refine ⟨(Tree.plan_size equal_examples.2.1).2.1,?_⟩
  intro run
  have h := (scheduled_bound run edge).2
  rw [unreduced same,equal_examples.2.2.2.2.2] at h
  split at h <;> omega

theorem early_nine (same : g ≤ retainedLimit) (sub : xs.Sublist sixteen)
    (edge : opening.pools.tip % period = 0) (early : opening.pools.tip < 2*period)
    (run : Scheduled g opening xs) : xs.length ≤ 9 := by
  have price : ∀ x ∈ xs, 10000000011 ≤ cutAmount g x.limit := by
    intro x h
    have mem : x ∈ sixteen := sub.subset h
    rw [List.eq_of_mem_replicate mem,cutAmount,if_pos same]
    exact Nat.le_refl _
  have bound := count_bound (by decide : 0 < 10000000011) price run edge
  rw [if_pos early] at bound
  omega

end Renewal.Capacity.Pressure
