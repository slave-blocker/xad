import Reservation
import Offsets
import Families.Linked

/-! Test the conservative reservation rule on the twelve closing
notices from Families.Linked. Between closures this projection sums
scheduled subsidies. It retains only the sixteen references read by
the next notice. It does not construct signatures or a Rust chain. -/
namespace Renewal.Recurring
open Xad Families

/-- The first address receives one side of the initial split. A miner
share sets the limit for the first two renewals. The renewed position
sets the limit for the remaining ten. -/
def bound (k : Nat) := 16500 - 2*(k-1)
def credit : Nat → Nat
  | 0 => 16499
  | k+1 => bound k - 2
def openingBudget : Nat → Nat
  | 0 => period * rate 0
  | k+1 => period * rate (k+1) + bound k

/-- A compressed projection of the old ring. Widening the low endpoint
to zero leaves both the reservation and next limit unchanged. -/
def records (k : Nat) : Table := ⟨0,⟨0,credit k⟩⟩ :: (others k).map reward

def before (k : Nat) : Reservation.Book :=
  ⟨⟨opening (k+2)-1,openingBudget k,(period-1)*rate (k+1)⟩,false,
   ⟨records k,16⟩,vacant⟩

def good (k : Nat) (w : Reservation.Book) : Prop :=
  Reservation.reserved (before k) (renewNotice k) = bound k ∧
  bound k = max (credit k) (share k) ∧
  w.pools.prior = openingBudget (k+1) ∧
  w.pools.current = 0 ∧ w.active = false ∧
  (lookup 0 w.prior.table).hi = credit (k+1) ∧
  openingBudget (k+1) ≤ retainedLimit ∧
  (lookup 0 (records k)).hi = credit k

/-- Factor the numerical calculation out of the list lookups. The
calendar check now has just twelve small scalar records. -/
def amounts (k : Nat) : Master :=
  ⟨opening (k+2),(period-1)*rate (k+1),bound k,2,0,0,openingBudget (k+1)⟩

def Ready (k : Nat) : Prop :=
  Monetary (before k).pools (amounts k) 0 ∧
  bound k = max (credit k) (share k) ∧ 2 < bound k ∧ bound k ≤ capacity ∧
  openingBudget (k+1) ≤ retainedLimit

instance (k) : Decidable (Ready k) := by unfold Ready; infer_instance

theorem closing_checks : (List.range 12).all (fun k => decide (Ready k)) = true := by
  decide

theorem once {t : Table} {r : Record} (unique : (t.map Record.slot).Nodup)
    (hr : r ∈ t) : t.filter (fun a => a.slot == r.slot) = [r] := by
  induction t with
  | nil => simp at hr
  | cons a t ih =>
    obtain ⟨absent,other⟩ := List.nodup_cons.mp unique
    rcases List.mem_cons.mp hr with rfl | rest
    · have none : t.filter (fun b => b.slot == r.slot) = [] := by
        apply List.filter_eq_nil.mpr
        intro b hb
        have ne : b.slot ≠ r.slot := fun eq => absent (List.mem_map.mpr ⟨b,hb,eq⟩)
        simp [ne]
      simp [none]
    · have ne : a.slot ≠ r.slot := fun eq => absent (List.mem_map.mpr ⟨r,rest,eq.symm⟩)
      simp [ne,ih other rest]

theorem lookup_absent {t : Table} (missing : 0 ∉ t.map Record.slot) :
    lookup 0 t = Range.empty := by
  induction t with
  | nil => rfl
  | cons a t ih =>
    simp only [List.map_cons,List.mem_cons,not_or] at missing
    rw [lookup,if_neg (Ne.symm missing.1),ih missing.2]

theorem catalog {k : Nat} (ready : Ready k) :
    (ids k).all (Reservation.reference (records k)) = true ∧
    (row (records k) (ids k)).hi = bound k ∧
    (lookup 0 (records k)).hi = credit k := by
  have listed : (records k).map Record.slot = ids k := by
    simp only [records,ids,List.map_cons,List.map_map,Function.comp_def,reward]
  have unique : ((records k).map Record.slot).Nodup := by
    rw [listed]
    exact (member_times k).2
  have valid : ∀ r ∈ records k, r.span.lo ≤ r.span.hi ∧ r.span.hi ≤ bound k := by
    intro r hr
    rw [ready.2.1]
    rcases List.mem_cons.mp hr with rfl | rest
    · exact ⟨Nat.zero_le _,Nat.le_max_left _ _⟩
    · obtain ⟨c,hc,rfl⟩ := List.mem_map.mp rest
      obtain ⟨j,_,rfl⟩ := List.mem_map.mp hc
      exact ⟨Nat.le_refl _,Nat.le_max_right _ _⟩
  have top : Small (bound k) (records k) := fun r hr => (valid r hr).2
  have base : (lookup 0 (records k)).hi = credit k := by
    have no := (List.nodup_cons.mp unique).1
    unfold records
    rw [lookup,if_pos rfl,lookup_absent no]
    exact Nat.max_eq_left (Nat.zero_le _)
  refine ⟨?_,Nat.le_antisymm (top.row _) ?_,base⟩
  · apply List.all_eq_true.mpr
    intro j hj
    rw [← listed] at hj
    obtain ⟨r,hr,rfl⟩ := List.mem_map.mp hj
    obtain ⟨order,le⟩ := valid r hr
    simp [Reservation.reference,once unique hr,order,Nat.le_trans le ready.2.2.2.1]
  · have high : ∀ c ∈ records k, c.span.hi ≤ (row (records k) (ids k)).hi := by
      intro c hc
      have inside := Offsets.in_lookup hc (show c.span.Has c.span.hi from
        ⟨(valid c hc).1,Nat.le_refl _⟩)
      rw [← listed]
      exact (row_mem (List.mem_map.mpr ⟨c,hc,rfl⟩) inside).2
    rw [ready.2.1]
    have first : monthly k 0 ∈ others k := List.mem_map.mpr ⟨0,List.mem_range.mpr (by decide),rfl⟩
    exact Nat.max_le.mpr ⟨high _ (List.mem_cons_self _ _),
      high _ (List.mem_cons.mpr (.inr (List.mem_map.mpr ⟨_,first,rfl⟩)))⟩

theorem debit_size {k : Nat} (ready : Ready k) :
    Reservation.reserved (before k) (renewNotice k) = bound k := by
  change (row (records k) (ids k)).hi + 0 + 0 = _
  exact (catalog ready).2.1

theorem agree_header {v : Reservation.Book} {b : Notice} {m : Master} {e : Nat}
    (money : Monetary v.pools m e) (height : b.height = m.height)
    (debit : Reservation.reserved v b = m.moved) (fees : b.fees = m.fees)
    (burn : b.burn = m.burn) (extra : b.extra = m.prover) :
    Reservation.header v b = m := by
  have carry := money.2.2.2.2.1
  have balance := money.2.2.2.2.2.2.2.2.2.1
  have issued : b.issuance = m.issue := by rw [Notice.issuance,extra,height]; rfl
  unfold Reservation.header
  rw [← carry,debit,fees,burn,extra,issued,height,← balance,Nat.add_sub_cancel]

theorem header_fields {k : Nat} (ready : Ready k) :
    Reservation.header (before k) (renewNotice k) = amounts k :=
  agree_header ready.1 rfl (debit_size ready) rfl rfl rfl

theorem accepted {k : Nat} (ready : Ready k) :
    Reservation.Check (before k) (renewNotice k) 0 := by
  have fields := header_fields ready
  obtain ⟨refs,high,_⟩ := catalog ready
  obtain ⟨money,_,positive,_,room⟩ := ready
  unfold Reservation.Check
  rw [fields]
  refine ⟨?_,money,?_,rfl,?_⟩
  · simp [renewNotice,solo,Families.renewalInput,Reservation.solos,before,
      (row_ids k 0).2,(member_times k).2,high,positive]
    exact List.all_eq_true.mp refs
  · change total Award.atoms ((minted (k+1) period 2).map rewardView) + 0 =
      rate (k+1) + 2
    rw [reward_sum,earned]
  · intro _
    change openingBudget (k+1) + OrdinalSerial.due (opening (k+2)) ≤ retainedLimit
    simpa only [OrdinalSerial.due,if_pos (seal_day (k+1)),Nat.add_zero] using room

theorem output_limit {k : Nat} (ready : Ready k) :
    (lookup 0 ((newAfter (before k).tape (renewNotice k)).reduce (amounts k).created).table).hi =
      credit (k+1) := by
  have high := (catalog ready).2.1
  have room := ready.2.2.2.2
  have away : 0 ∉ ((minted (k+1) period 2).map reward).map Record.slot := by
    simp only [minted,extras,List.map_cons,List.map_map,Function.comp_def,reward,coin,miner,
      List.mem_cons,not_or,List.mem_map]
    unfold period
    constructor
    · decide
    · rintro ⟨j,_,eq⟩; omega
  rw [Catalog.reduce,Reservation.lookup_price]
  change cutAmount (openingBudget (k+1))
    (lookup 0 (newAfter (before k).tape (renewNotice k)).table).hi = _
  rw [cutAmount,if_pos room]
  simp only [newAfter,issueRecords,renewNotice,solo,additions,Sheet.outputs,List.map_cons,
    List.map_nil,List.append_nil,award_records,Reservation.Book.tape,before,vacant,
    List.nil_append,List.cons_append]
  have dest : ((Families.renewalInput k).receipt (records k)).slot = 0 := rfl
  rw [lookup,if_pos dest,lookup_absent away]
  change max ((row (records k) (ids k)).hi - 2) 0 = bound k - 2
  rw [high,Nat.max_eq_left (Nat.zero_le _)]


theorem succeeded {v b e} (h : Reservation.Check v b e) :
    Reservation.check v b e = some (Reservation.post v b) := if_pos h

theorem closing {k : Nat} (window : k < 12) :
    ∃ w, Reservation.check (before k) (renewNotice k) 0 = some w ∧ good k w := by
  have ready := of_decide_eq_true (List.all_eq_true.mp closing_checks k (List.mem_range.mpr window))
  have fields := header_fields ready
  have cut : (amounts k).seal := seal_day (k+1)
  have room := ready.2.2.2.2
  refine ⟨_,succeeded (accepted ready),debit_size ready,ready.2.1,?_,?_,?_,?_,room,
    (catalog ready).2.2⟩
  all_goals simp only [Reservation.post,fields,if_pos cut,finish]
  · exact Nat.min_eq_left room
  · exact output_limit ready

/-- Across intermediate quiet periods both the last budget and the
renewed position's upper limit agree with the next closing input. -/
theorem linked {k : Nat} (later : k+1 < 12) :
    ∃ w, Reservation.check (before k) (renewNotice k) 0 = some w ∧
      w.pools.prior = (before (k+1)).pools.prior ∧
      (lookup 0 w.prior.table).hi = (lookup 0 (before (k+1)).prior.table).hi := by
  obtain ⟨w,ok,_,_,amount,_,_,out,_,_⟩ := closing (k := k) (by omega)
  obtain ⟨_,_,_,_,_,_,_,_,_,incoming⟩ := closing later
  exact ⟨w,ok,amount,out.trans incoming.symm⟩

/-- An arbitrary starting value in the family fits every one of the
twelve common public budgets. The two-atom fee leaves a positive net. -/
theorem individual {x k : Nat} (lo : 25 ≤ x) (hi : x ≤ 16498) (window : k < 12) :
    let gross := x-2*k
    2 < gross ∧ gross ≤ bound k ∧
    gross-2 = x-2*(k+1) ∧ x-2*(k+1) ≤ credit (k+1) ∧
    period * rate (k+1) + gross ≤ openingBudget (k+1) := by
  simp only [credit,openingBudget,bound]
  omega

theorem final_budget : openingBudget 12 = 2073616480 ∧ credit 12 = 16478 := by decide

/-- The independent log realization and the closing checks use the
same twelve notices. The one public closing budget cannot identify
the final exact stock within this family of arithmetic examples. -/
theorem compatible {q : Nat} (hq : 2^254 ≤ q) :
    (∀ k < 12, ∃ w, Reservation.check (before k) (renewNotice k) 0 = some w ∧ good k w) ∧
    ∃ v, replay .strict start (logAt 12) = some v ∧
      ∀ x, 25 ≤ x → x ≤ 16498 → ∃ xs s,
        Realized q (logAt 12) xs v s ∧
        s.pools.stock = 2073600000 + (x-22) ∧ s.pools.stock ≤ openingBudget 12 ∧
        coin 12 0 (x-24) ∈ s.prior.left ∧ x-24 ≤ credit 12 ∧
        (∀ k < 12, 2 < x-2*k ∧ x-2*k ≤ bound k) := by
  obtain ⟨_,_,_,v,checked,many⟩ := twelve hq
  refine ⟨fun _ h => closing h,v,checked,?_⟩
  intro x lo hi
  obtain ⟨xs,s,history,_,_,total,live,_⟩ := many x lo hi
  obtain ⟨stock,last⟩ := final_budget
  refine ⟨xs,s,history,total,by omega,live,by omega,?_⟩
  intro k hk
  have ok := individual lo hi hk
  exact ⟨ok.1,ok.2.1⟩

end Renewal.Recurring
