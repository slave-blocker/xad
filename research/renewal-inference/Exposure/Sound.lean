import Exposure.Gate

/-! Any tighter interval containing the true charge can be used in the
same monetary step. No secret choices occur in the numerical evaluator. -/
namespace Renewal.Exposure
open Xad
open OrdinalSerial (Frame materialize)

variable {F : Type} {q p e : Nat} {s : State} {v : Tape} {z : Scan}
variable {f : Frame F} {ss : List Sheet} {policy : Policy} {g : Range}

theorem schedule (h : Report q v s f ss) (ok : Gate policy v (notice f ss) e g) :
    Scheduled v f e := by
  obtain ⟨step,earn,allowance,room,mine,award,_⟩ := ok
  have facts := h.seen
  simp only [notice,reward_sum,Notice.burn,Notice.fees,facts.fee,facts.burn] at mine award
  exact ⟨step,earn,allowance,room,mine,award⟩

theorem exact_reduction (inRange : g.Has (materialize s f).master.created)
    (ok : Gate .strict v (notice f ss) e g) :
    reduction (materialize s f).master =
      if (notice f ss).seal then g.hi - retainedLimit else 0 := by
  have test := ok.2.2.2.2.2.2.2.2.2.1
  by_cases cut : (materialize s f).master.seal
  · have yes : (notice f ss).seal = true := decide_eq_true cut
    rw [reduction,if_pos cut,if_pos yes]
    exact strict_reduction inRange test
  · have no : (notice f ss).seal ≠ true := fun h => cut (of_decide_eq_true h)
    rw [reduction,if_neg cut,if_neg no]

theorem settle (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Report q v s f ss)
    (inRange : g.Has (materialize s f).master.created)
    (ok : Gate policy v (notice f ss) e g) :
    Tracks (commitAt v (notice f ss) g) (advance s (materialize s f)) := by
  have acc := Availability.reference tr h (schedule h ok)
  have safe := step_sound hq tr.sound acc
  obtain ⟨old,cur⟩ := h.catalogs tr
  have amount : value (remainingNow s (materialize s f)).left =
      (materialize s f).master.created := by
    have step := (exact_charges hq tr.sound acc).2
    have eq := acc.publicCheck.2.2.2.2.2.2.2.2.2.1
    have carry := acc.publicCheck.2.2.2.2.1
    rw [carry,← tr.exactCurrent] at eq
    omega
  have public := ok.2.2.2.2.2.2.2.2.2.1
  refine ⟨safe,?_,?_,?_,?_,?_,?_,?_⟩
  · rw [advance_pools,tip]
    unfold finish
    split <;> rfl
  all_goals by_cases cut : (materialize s f).master.seal
  all_goals try
    have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [commitAt,if_pos yes,advance,if_pos cut,finish,Pools.stock,Nat.add_zero]
  all_goals try
    have no : (notice f ss).seal ≠ true := fun hx => cut (of_decide_eq_true hx)
    simp only [commitAt,if_neg no,advance,if_neg cut,finish,Pools.stock]
  · exact inRange.clip _
  · exact h.stock_exact tr
  · exact Range.point _
  · exact inRange
  · have eq := price_records public inRange cur.align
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
    unfold dustBound at *
    split
    · next small =>
      rw [if_pos (Nat.le_trans inRange.2 small)] at dust
      exact dust
    · split at dust
      · simp only [Range.exact,Range.Has] at dust
        exact ⟨Nat.zero_le _,Nat.le_trans dust.2 (Nat.zero_le _)⟩
      · exact dust
  · exact (h.old_bound tr).2
  · rfl
  · exact amount

structure Valid (p : Nat) (z : Scan) (s : State) : Prop where
  track : Tracks z.tape s
  backs : Backs p z.book s.pools.current s.prior.left

theorem start_valid (h : Tracks v s) (p : Nat) : Valid p (resume v) s :=
  ⟨h,init h.current⟩

structure Verified (q : Nat) (z : Scan) (s : State) (f : Frame F) (ss : List Sheet) : Prop where
  report : Report q z.tape s f ss
  reads : Reads z.tape.prior.table (members ss) (selected f.batch.old)

theorem evidence [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Scalar.Laws F]
    {m : Encoding F q} (hq : 2^254 ≤ q) (tr : Valid p z s) (h : Checked m s f ss) :
    Verified q z s f ss :=
  ⟨report hq tr.track h,reads hq tr.track.old.align h.rows⟩

theorem estimate_contains (tr : Valid p z s) (h : Verified q z s f ss) (policy : Policy) :
    (selectedRange policy p z (notice f ss)).Has (materialize s f).master.created := by
  unfold selectedRange choose
  split
  · exact h.report.gross_exact tr.track
  · exact exact_estimate tr.track h.report h.reads tr.backs

theorem step (hq : 2^254 ≤ q) (tr : Valid p z s) (h : Verified q z s f ss)
    (ok : Approved policy p z (notice f ss) e) :
    Accepted q s (materialize s f) e ∧
    Valid p (next policy p z (notice f ss)) (advance s (materialize s f)) :=
  ⟨Availability.reference tr.track h.report (schedule h.report ok),
    settle hq tr.track h.report (estimate_contains tr h policy) ok,
    rollover tr.track h.report h.reads tr.backs⟩

theorem admit (tr : Valid p z s) (h : Verified q z s f ss) (costs : Scheduled z.tape f e)
    (test : permitted policy z.tape (notice f ss) (estimate p z.book z.tape (notice f ss))) :
    Approved policy p z (notice f ss) e := by
  have facts := h.report.seen
  obtain ⟨prev,now⟩ := h.report.count_ok tr.track
  refine ⟨costs.height,costs.earned,costs.allowed,costs.room,?_,?_,prev,now,
    (estimate_contains tr h policy).order,?_,post_reserve costs.height costs.room (within _ _ _ _)⟩
  · simp only [notice,Notice.burn,Notice.fees,reward_sum,facts.burn,facts.fee]
    exact costs.miner
  · simp only [notice,reward_sum]; exact costs.prover
  · unfold selectedRange choose
    split
    · assumption
    · exact test

end Renewal.Exposure
