import Evidence

/-! Composition with the pinned payment, funding and stock theorems. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame materialize scan_facts)

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {v : Tape} {s : State} {f : Frame F}
variable {ss : List Sheet} {p : Policy} {e : Nat}

namespace Report
omit [Laws F] [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]

theorem accepted (tr : Tracks v s) (h : Report q v s f ss)
    (ok : Audit p v (notice f ss) e) : Accepted q s (materialize s f) e := by
  obtain ⟨order,earn,allowance,room,mine,award,_,_,_,_,post⟩ := ok
  have seen := h.seen
  have deb := debits_paid tr h
  have upper := (before_after tr h).1.2
  rw [tr.tip] at room order
  have fit := Nat.le_trans (Nat.add_le_add_right
    (Nat.add_le_add_right tr.stock.2 _) _) room
  have cap := tr.sound.valid.2.1
  unfold Pools.stock at cap
  have old := deb.gross
  have costs := deb.covered
  refine ⟨⟨order,earn,allowance,fit,rfl,deb.gross,deb.covered,deb.costs,deb.funded,?_,
    Nat.le_trans (Nat.add_le_add_right upper _) post⟩,
    h.payments (show f.batch.moved ≤ capacity by omega),
    h.distinct,h.fresh,rfl,rfl,rfl,?_⟩
  · change s.pools.current + f.batch.moved + f.issue - f.batch.burn + f.batch.burn =
      s.pools.current + f.batch.moved + f.issue
    omega
  · simp only [notice,reward_sum,Notice.burn,Notice.fees,seen.fee,seen.burn] at mine award
    change value (f.miners ++ f.provers) + f.batch.burn = f.issue + f.batch.fee
    unfold value at *
    rw [total_append,Frame.issue]
    omega

theorem correct_price (tr : Tracks v s) (h : Report q v s f ss)
    (ok : Audit p v (notice f ss) e) :
    let b := materialize s f
    let priceUsed := (gross v (notice f ss)).hi
    (remainingNow s b).issued.map (scaled b.master.created) =
      (remainingNow s b).issued.map (scaled priceUsed) := by
  obtain ⟨_,_,_,_,_,_,_,_,_,policy,_⟩ := ok
  exact price_records policy (gross_exact tr h) (catalogs tr h).2.align

theorem current_exact (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Report q v s f ss)
    (ok : Audit p v (notice f ss) e) :
    value (remainingNow s (materialize s f)).left = (materialize s f).master.created := by
  have acc := accepted tr h ok
  have step := (exact_charges hq tr.sound acc).2
  have eq := acc.publicCheck.2.2.2.2.2.2.2.2.2.1
  have carry := acc.publicCheck.2.2.2.2.1
  rw [carry,← tr.exactCurrent] at eq
  omega

theorem install_step (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Report q v s f ss)
    (ok : Audit p v (notice f ss) e) :
    Tracks (install v (notice f ss)) (advance s (materialize s f)) := by
  have acc := accepted tr h ok
  have safe := step_sound hq tr.sound acc
  obtain ⟨stock,now⟩ := before_after tr h
  obtain ⟨old,cur⟩ := catalogs tr h
  have amount := current_exact hq tr h ok
  refine ⟨safe,?_,?_,?_,?_,?_,?_,?_⟩
  · rw [advance_pools,installed_tip]
    unfold finish
    split <;> rfl
  · rw [advance_pools]; exact stock
  · rw [advance_pools]; exact now
  all_goals by_cases cut : (materialize s f).master.seal
  all_goals try
    have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [install,if_pos yes,advance,if_pos cut,finish]
  all_goals try
    have no : (notice f ss).seal ≠ true := fun hx => cut (of_decide_eq_true hx)
    simp only [install,if_neg no,advance,if_neg cut,finish]
  · have eq := correct_price tr h ok
    constructor
    · simp only [roll,Catalog.reduce]
      rw [eq]
      exact cur.align.price _
    · exact cur.sub.map _
    · simpa only [roll,Catalog.reduce,List.length_map] using cur.count
  · exact old
  · exact empty_index
  · exact cur
  · have dust := dust_sound _ amount
    rw [show (newAfter v (notice f ss)).left = _ from cur.count]
    have hi := (gross_exact tr h).2
    unfold dustBound at *
    split
    · next small =>
      rw [if_pos (Nat.le_trans hi small)] at dust
      exact dust
    · next large =>
      split at dust
      · simp only [Range.exact,Range.Has] at dust
        exact ⟨Nat.zero_le _,Nat.le_trans dust.2 (Nat.zero_le _)⟩
      · exact dust
  · exact (old_bound tr h).2
  · rfl
  · exact amount

theorem losses (tr : Tracks v s) (h : Report q v s f ss) :
    (expiryEstimate v (notice f ss)).Has (expiry s.pools (materialize s f).master) ∧
    (reductionEstimate v (notice f ss)).Has (reduction (materialize s f).master) := by
  have g := gross_exact tr h
  have old := (old_bound tr h).1
  have combined := (stock_exact tr h).sub g
  rw [Nat.add_sub_cancel] at combined
  by_cases cut : (materialize s f).master.seal
  · have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [expiryEstimate,reductionEstimate,expiry,reduction,if_pos cut,if_pos yes]
    exact ⟨old.meet combined,g.sub (Range.point _)⟩
  · have no : (notice f ss).seal ≠ true := fun hx => cut (of_decide_eq_true hx)
    simp only [expiryEstimate,reductionEstimate,expiry,reduction,if_neg cut,if_neg no]
    exact ⟨Range.point _,Range.point _⟩

theorem reduction_public (tr : Tracks v s) (h : Report q v s f ss)
    (ok : Audit .strict v (notice f ss) e) :
    reduction (materialize s f).master = (reductionEstimate v (notice f ss)).hi := by
  obtain ⟨_,_,_,_,_,_,_,_,_,policy,_⟩ := ok
  by_cases cut : (materialize s f).master.seal
  · have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [reductionEstimate,reduction,if_pos cut,if_pos yes]
    exact strict_reduction (gross_exact tr h) policy
  · have no : (notice f ss).seal ≠ true := fun hx => cut (of_decide_eq_true hx)
    simp only [reductionEstimate,reduction,if_neg cut,if_neg no]; rfl

end Report

theorem accepted (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (ok : Audit p v (notice f ss) e) : Accepted q s (materialize s f) e :=
  (report hq tr h).accepted tr ok

theorem install_step (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (ok : Audit p v (notice f ss) e) :
    Tracks (install v (notice f ss)) (advance s (materialize s f)) :=
  (report hq tr h).install_step hq tr ok

end Renewal
