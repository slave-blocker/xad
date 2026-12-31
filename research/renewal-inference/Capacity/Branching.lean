import Capacity.Selection

/-! Payment histories projected to amounts and public limits. Each list
occurrence denotes one live position. A step removes its inputs before
crediting its outputs. The sum of limits is a sum of separate worst cases.
It is neither the joint spendable balance nor a master field. -/
namespace Renewal.Capacity.Branching
open Xad

structure Claim where
  atoms : Nat
  limit : Nat
  deriving Repr, DecidableEq

def money (xs : List Claim) := total Claim.atoms xs
def limits (xs : List Claim) := total Claim.limit xs
def gap (xs : List Claim) := limits xs - money xs
def Covered (xs : List Claim) := ∀ x ∈ xs, x.atoms ≤ x.limit ∧ x.limit ≤ capacity

theorem covered_totals {xs : List Claim} (ok : Covered xs) :
    money xs ≤ limits xs ∧ limits xs ≤ xs.length * capacity := by
  refine ⟨?_,total_bound _ _ _ (fun x mem => (ok x mem).2)⟩
  unfold money limits
  induction xs with
  | nil => simp
  | cons x xs ih =>
    exact Nat.add_le_add (ok x (by simp)).1 (ih (fun y h => ok y (by simp [h])))

theorem rearrange (f : Claim → Nat) {xs ys} (p : List.Perm xs ys) :
    total f xs = total f ys := by
  induction p with
  | nil => rfl
  | cons _ _ ih => simp [ih]
  | swap => simp [Nat.add_left_comm]
  | trans _ _ left right => exact left.trans right

structure Flow where
  fees : Nat
  wider : Nat
  tighter : Nat
  copied : Nat
  deriving Repr, DecidableEq

def Flow.plus (a b : Flow) : Flow :=
  ⟨a.fees+b.fees,a.wider+b.wider,a.tighter+b.tighter,a.copied+b.copied⟩

/-- U is the common capped upper limit on the payment group. It can
incorporate a tighter joint bound than independent input ring maxima. -/
structure Transfer where
  spent : List Claim
  received : List Nat
  fee : Nat
  upper : Nat
  deriving Repr, DecidableEq

namespace Transfer

def issued (t : Transfer) := t.received.map fun a => Claim.mk a t.upper

structure Funded (t : Transfer) : Prop where
  inputs : t.spent.length = 1 ∨ t.spent.length = 2
  outputs : t.received.length = 1 ∨ t.received.length = 2
  fee : 1 ≤ t.fee
  balance : money t.spent = total id t.received + t.fee
  covered : total id t.received ≤ t.upper
  capped : t.upper ≤ capacity

def flow (t : Transfer) : Flow :=
  ⟨t.fee,t.upper + t.fee - limits t.spent,limits t.spent - (t.upper + t.fee),
    if t.received.length = 2 then t.upper else 0⟩

theorem issued_value (t : Transfer) : money t.issued = total id t.received := by
  rw [money,issued,total_map]
  rfl

theorem issued_limit (t : Transfer) : limits t.issued = t.received.length * t.upper := by
  rw [limits,issued,total_map]
  induction t.received with
  | nil => simp
  | cons _ xs ih => simp [ih,Nat.succ_mul,Nat.add_comm]

theorem member_value {a : Nat} {xs : List Nat} (h : a ∈ xs) :
    a ≤ total id xs := by
  induction xs with
  | nil => simp at h
  | cons x xs ih =>
    simp only [total_cons,id_eq]
    rcases List.mem_cons.mp h with rfl | rest
    · omega
    · have := ih rest
      omega

theorem issued_covered {t : Transfer} (ok : t.Funded) : Covered t.issued := by
  intro x mem
  obtain ⟨a,ha,rfl⟩ := List.mem_map.mp mem
  exact ⟨Nat.le_trans (member_value ha) ok.covered,ok.capped⟩

theorem local_limits {t : Transfer} (ok : t.Funded) :
    limits t.issued + t.flow.fees + t.flow.tighter =
      limits t.spent + t.flow.wider + t.flow.copied := by
  rw [issued_limit]
  rcases ok.outputs with len | len <;> simp [flow,len,Nat.mul_comm] <;> omega

end Transfer

/-- Arbitrary finite histories. Composition allows a merge to use
children of different splits. Parallel composition partitions the inputs
by occurrence. An untouched complement can travel through either form. -/
inductive History : List Claim → List Claim → Flow → Prop
  | idle (xs) : History xs xs ⟨0,0,0,0⟩
  | pay {xs ys rest} {t : Transfer} (ok : t.Funded)
      (before : xs.Perm (t.spent ++ rest)) (after : ys.Perm (t.issued ++ rest)) :
      History xs ys t.flow
  | follow {xs ys zs a b} (first : History xs ys a) (second : History ys zs b) :
      History xs zs (a.plus b)
  | beside {xs ys ws zs a b} (left : History xs ys a) (right : History ws zs b) :
      History (xs ++ ws) (ys ++ zs) (a.plus b)

variable {xs ys : List Claim} {f : Flow}

theorem remains_covered (run : History xs ys f) (initial : Covered xs) : Covered ys := by
  induction run with
  | idle => exact initial
  | pay ok before after =>
    intro x h
    rcases List.mem_append.mp (after.subset h) with fresh | rest
    · exact Transfer.issued_covered ok x fresh
    · exact initial x (before.symm.subset (List.mem_append.mpr (.inr rest)))
  | follow _ _ left right => exact right (left initial)
  | beside _ _ left right =>
    intro x h
    rcases List.mem_append.mp h with l | r
    · exact left (fun y hy => initial y (List.mem_append.mpr (.inl hy))) x l
    · exact right (fun y hy => initial y (List.mem_append.mpr (.inr hy))) x r

theorem history_totals (run : History xs ys f) :
    money ys + f.fees = money xs ∧
    limits ys + f.fees + f.tighter = limits xs + f.wider + f.copied ∧
    ys.length ≤ xs.length + f.fees := by
  induction run with
  | idle => simp
  | @pay xs ys rest t ok before after =>
    have eq := ok.balance
    have budget := Transfer.local_limits ok
    have le := ok.fee
    have i := ok.inputs
    have o := ok.outputs
    have v := t.issued_value
    have size : t.issued.length = t.received.length := by simp [Transfer.issued]
    unfold money limits at *
    rw [rearrange Claim.atoms after,rearrange Claim.atoms before,
        rearrange Claim.limit after,rearrange Claim.limit before,after.length_eq,before.length_eq]
    simp only [total_append,List.length_append,Transfer.flow] at *
    omega
  | follow _ _ left right =>
    simp only [Flow.plus]
    omega
  | beside _ _ left right =>
    simp only [Flow.plus,money,limits,total_append,List.length_append] at *
    omega

theorem history_gap (run : History xs ys f) (initial : Covered xs) :
    gap ys + f.tighter = gap xs + f.wider + f.copied := by
  have := history_totals run
  have h₀ := (covered_totals initial).1
  have h₁ := (covered_totals (remains_covered run initial)).1
  unfold gap
  omega

theorem bounded_limits (run : History xs ys f) (initial : Covered xs) :
    limits ys ≤ (xs.length + f.fees) * capacity := by
  exact Nat.le_trans (covered_totals (remains_covered run initial)).2
    (Nat.mul_le_mul_right _ (history_totals run).2.2)

theorem total_minimum {α : Type} {k : Nat} {xs : List α} {v : α → Nat}
    (h : ∀ x ∈ xs, k ≤ v x) : xs.length * k ≤ total v xs := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    rw [List.length_cons,Nat.succ_mul,Nat.add_comm,total_cons]
    exact Nat.add_le_add (h x (by simp)) (ih (fun y hy => h y (by simp [hy])))

/-- In an unreduced period, each position that is to survive a later
two-atom fee needs three atoms. Creating each extra position also
requires at least one ordinary fee, even with arbitrary merges. -/
theorem renewable_count (run : History xs ys f) (ready : ∀ y ∈ ys, 3 ≤ y.atoms) :
    ys.length ≤ (money xs + xs.length) / 4 := by
  have enough : ys.length * 3 ≤ money ys := total_minimum (v := Claim.atoms) ready
  have := history_totals run
  omega

/-- An ordinary transfer contributes no reserve to an otherwise
arbitrary list of sheets, for all four input/output shapes. -/
theorem ordinary_neutral (t : Table) (rows : List (List Nat)) (dest : List Nat)
    (fee : Nat) (tail : List Sheet) :
    (incoming t (.standard rows dest fee 0 :: tail)).hi = (incoming t tail).hi := by
  simp [incoming,Sheet.imports,Range.add,Range.exact]

def source (t : Table) (c : Coin) : Claim := ⟨c.atoms,(lookup c.slot t).hi⟩

def projection (t : Table) (p : Payment) (upper : Nat) : Transfer :=
  ⟨(selected p.current).map (source t),p.outputs.map Coin.atoms,p.fee,upper⟩

def independent (t : Table) (p : Payment) :=
  min ((estimate t (p.current.map slots)).hi - p.fee) capacity

theorem projection_balance {p : Payment} {prior now : List Coin}
    (balanced : Balanced prior now p) (ordinary : p.old = []) (t : Table) (u : Nat) :
    money (projection t p u).spent = total id (projection t p u).received + p.fee := by
  have eq := balanced.payment
  simp only [Payment.inOld,ordinary,selected,List.map_nil,value,total_nil,Nat.zero_add,
    Payment.inNow,Payment.credit,total_map] at eq
  simp only [money,projection,total_map,source,id_eq,selected]
  exact eq

/-- Link to the inherited integer verifier. The joint ceiling may be
provided by a more precise distinct-input solver. Its coverage and cap
are explicit hypotheses of this version. -/
theorem projection_funded {p : Payment} {prior now : List Coin} {q u : Nat}
    (hq : 2^254 ≤ q) (checked : Local q prior now p) (ordinary : p.old = [])
    (ins : p.current.length = 1 ∨ p.current.length = 2)
    (outs : p.outputs.length = 1 ∨ p.outputs.length = 2)
    (fee : 1 ≤ p.fee) (covers : p.credit ≤ u) (cap : u ≤ capacity) (t : Table) :
    (projection t p u).Funded := by
  refine ⟨?_,?_,fee,projection_balance (local_balance hq checked) ordinary t u,?_,cap⟩
  · simpa [projection,selected] using ins
  · simpa [projection] using outs
  · simpa [projection,total_map,Payment.credit,value] using covers

theorem independent_covers {p : Payment} {prior now : List Coin} {t : Table}
    (balanced : Balanced prior now p) (ordinary : p.old = []) (aligned : Aligned t now)
    (cap : p.credit ≤ capacity) : p.credit ≤ independent t p := by
  have bound : p.inNow ≤ (estimate t (p.current.map slots)).hi :=
    (selected_total aligned balanced.linksNow balanced.lookupNow).2
  have old : p.inOld = 0 := by simp [Payment.inOld,ordinary,selected,value]
  have eq := balanced.payment
  unfold independent
  omega

/-- This is the coarser estimate in Sheet.outputs. It is not a claim
that every multi-input Rust budget attains independent row maxima. -/
theorem sheet_limits (p : Payment) (prior t : Table) :
    ((ordinary p).outputs prior t).map (fun r => r.span.hi) =
      (projection t p (independent t p)).issued.map Claim.limit := by
  simp only [ordinary,Sheet.outputs,split,List.map_map,Function.comp_def,limited,
    Range.clip,projection,Transfer.issued,independent,Range.sub,Range.exact]
  apply List.map_congr_left
  intro c _
  split <;> rfl

theorem split_upper (t : Table) (ids : List Nat) (x y fee : Nat)
    (gross : Nat) (h : (row t ids).hi = gross) (cap : gross ≤ capacity) :
    ((Sheet.standard [ids] [x,y] fee 0).outputs [] t).map (fun r => r.span.hi) =
      [gross - fee,gross - fee] := by
  simp [Sheet.outputs,split,estimate,h,limited,Range.clip,Range.sub,Range.add,
    Range.exact,Nat.min_eq_left (show gross - fee ≤ capacity by omega)]

end Renewal.Capacity.Branching
