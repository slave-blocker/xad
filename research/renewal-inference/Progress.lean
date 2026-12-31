import Dominance

/-! Future subsidies, no-import progress, and explicit sufficient
conditions for admitting a solo renewal with no posted range. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame materialize due)

/-- The scheduler switches rates at the seal after the second period.
Repeated heights wrap only at a period boundary. -/
theorem reserve_moves (t : Nat) :
    subsidy (nextHeight t) + miningReserve (nextHeight t) ≤ miningReserve t ∨
    (nextHeight t % period = 0 ∧ retainedLimit + miningReserve (nextHeight t) ≤ capacity) := by
  by_cases wrap : t = 7 * period
  · subst t; decide
  rw [nextHeight,if_neg wrap]
  by_cases early : t+1 < 2 * period
  · left
    simp only [miningReserve,if_pos early,if_pos (show t < 2*period by omega),subsidy,
      if_neg (show t+1 ≠ 0 by omega),if_pos (Nat.le_of_lt early)]
    omega
  by_cases first : t+1 = 2 * period
  · right; rw [first]; decide
  have tail : 2*period ≤ t := by omega
  simp only [miningReserve,if_neg (Nat.not_lt.mpr tail),if_neg early,subsidy,
    if_neg (show t+1 ≠ 0 by omega),if_neg (show ¬t+1 ≤ 2*period by omega)]
  by_cases ends : (t+1) % period = 0
  · right; rw [ends]; decide
  · left; unfold period at *; omega

theorem due_moves {t : Nat} (inside : t % period ≠ 0) :
    subsidy (nextHeight t) + due (nextHeight t) = due t := by
  have ordinary : t ≠ 7*period := by intro h; rw [h] at inside; exact inside (by decide)
  have nonzero : t ≠ 0 := by intro h; rw [h] at inside; exact inside (by decide)
  have same : subsidy (t+1) = subsidy t := by
    unfold subsidy period at *
    repeat' first | omega | split
  simp only [nextHeight,if_neg ordinary,due,if_neg inside,same]
  unfold subsidy period at *
  repeat' first | omega | split

theorem post_room {v : Tape} {b : Notice} (height : b.height = nextHeight v.tip)
    (room : v.stock.hi + miningReserve v.tip + b.extra ≤ capacity) :
    (install v b).stock.hi + miningReserve b.height ≤ capacity := by
  have grossBound : (gross v b).hi ≤ (stockBeforeCut v b).hi :=
    Nat.le_trans (Nat.min_le_right _ _) (Nat.sub_le _ _)
  rcases reserve_moves v.tip with moves | closing
  · rw [← height] at moves
    have funds : (stockBeforeCut v b).hi + miningReserve b.height ≤ capacity := by
      simp only [stockBeforeCut,Range.flow,Notice.issuance]
      omega
    unfold install; dsimp only; split
    · simp only [Range.clip]; omega
    · exact funds
  · rw [← height] at closing
    have yes : b.seal = true := decide_eq_true closing.1
    simp only [install,if_pos yes,Range.clip]
    omega

def Prepared (v : Tape) :=
  v.stock.hi + miningReserve v.tip ≤ capacity ∧
  (v.current.lo = v.current.hi ∨
    (v.tip % period ≠ 0 ∧ v.current.hi + due v.tip ≤ retainedLimit))

theorem prepared_start : Prepared start := ⟨by decide,.inl rfl⟩

theorem prepared_next {p v b e} (ok : Audit p v b e) : Prepared (install v b) := by
  obtain ⟨_,_,_,_,_,_,_,_,_,rule,cap⟩ := ok
  unfold Prepared
  rw [installed_tip]
  refine ⟨cap,?_⟩
  by_cases cut : b.seal = true
  · left; simp only [install,if_pos cut]; rfl
  · simp only [install,if_neg cut]
    rcases rule with eq | small | later
    · exact .inl eq
    · exact .inr ⟨fun h => cut (decide_eq_true h),small⟩
    · exact False.elim (cut later.2.1)

/-- This condition includes split, merge and burn traffic funded
by the current inventory. It makes no claim that miners possess
a required number of inputs or that a checkpoint can be skipped. -/
theorem stays_allowed {v : Tape} {b : Notice} (p : Policy) (ready : Prepared v)
    (height : b.height = nextHeight v.tip) (quiet : total Sheet.old b.sheets = 0)
    (normal : b.extra = 0) (ordered : (gross v b).lo ≤ (gross v b).hi) :
    Allowed p (gross v b) (newAfter v b).table b.seal (due b.height) := by
  have within := Range.meet_left (byRows v b) ((stockBeforeCut v b).sub (remaining v b))
  change (gross v b).Within (byRows v b) at within
  simp only [Range.Within,byRows,Range.flow,Range.add,no_imports _ quiet,Range.exact,
    Notice.issuance,normal,Nat.add_zero] at within
  rcases ready.2 with eq | inside
  · left; omega
  · right; left
    have moves := due_moves inside.1
    rw [← height] at moves
    omega

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {v : Tape} {s : State} {f : Frame F}
variable {ss : List Sheet} {p : Policy} {e : Nat}

/-- All monetary checks besides the new cut rule. The parent reserve
prices any award before taking this frame's burn into account. -/
structure Scheduled (v : Tape) (f : Frame F) (e : Nat) : Prop where
  height : f.height = nextHeight v.tip
  earned : f.award = e
  allowed : f.award = 0 ∨ 20 ≤ f.award ∧ f.award ≤ maxProver
  room : v.stock.hi + miningReserve v.tip + f.award ≤ capacity
  miner : value f.miners + f.batch.burn = subsidy f.height + f.batch.fee
  prover : value f.provers = f.award

omit [Laws F] [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] in
theorem Report.admit_iff (tr : Tracks v s) (h : Report q v s f ss)
    (schedule : Scheduled v f e) :
    Audit p v (notice f ss) e ↔
      Allowed p (gross v (notice f ss)) (newAfter v (notice f ss)).table
        (notice f ss).seal (due f.height) := by
  constructor
  · rintro ⟨_,_,_,_,_,_,_,_,_,rule,_⟩; exact rule
  · intro rule
    obtain ⟨prev,now⟩ := h.count_ok tr
    have facts := h.seen
    refine ⟨schedule.height,schedule.earned,schedule.allowed,schedule.room,?_,?_,prev,now,
      (h.gross_exact tr).order,rule,post_room schedule.height schedule.room⟩
    · simp only [notice,Notice.burn,Notice.fees,reward_sum,facts.burn,facts.fee]
      exact schedule.miner
    · simp only [notice,reward_sum]; exact schedule.prover

theorem admit_iff (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (schedule : Scheduled v f e) :
    Audit p v (notice f ss) e ↔
      Allowed p (gross v (notice f ss)) (newAfter v (notice f ss)).table
        (notice f ss).seal (due f.height) :=
  (report hq tr h).admit_iff tr schedule

theorem room_suffices (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (schedule : Scheduled v f e)
    (fits : (byRows v (notice f ss)).hi + due f.height ≤ retainedLimit) :
    Audit p v (notice f ss) e := by
  apply (admit_iff hq tr h schedule).mpr
  exact .inr (.inl (Nat.le_trans (Nat.add_le_add_right (Nat.min_le_left _ _) _) fits))

theorem ordinary_progress (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (schedule : Scheduled v f e) (ready : Prepared v) (quiet : f.batch.old = [])
    (normal : f.award = 0) : Audit p v (notice f ss) e := by
  apply (admit_iff hq tr h schedule).mpr
  have zero : total Sheet.old (notice f ss).sheets = 0 := by
    simp only [notice,(recorded hq tr h).old,quiet,List.length_nil]
  exact stays_allowed p ready schedule.height zero normal (gross_exact hq tr h).order

omit [Laws F] in
theorem prepared {log xs removed} (run : Branch m p log xs v s removed) : Prepared v := by
  cases run with
  | genesis => exact prepared_start
  | extend _ _ ok => exact prepared_next ok

def plain (m : Encoding F q) (tip : Nat) (coins : List Coin) : Frame F :=
  ⟨nextHeight tip,[],coins,[],0,OrdinalSerial.zeroEnd m,0,0⟩

theorem plain_step {log xs removed} (hq : 2^254 ≤ q) (run : Branch m p log xs v s removed)
    (coins : List Coin) (paid : value coins = subsidy (nextHeight v.tip)) :
    let a := plain m v.tip coins
    Branch m p (log ++ [(notice a [],0)]) (xs ++ [(materialize s a,0)])
      (install v (notice a [])) (advance s (materialize s a))
      (removed + a.batch.burn + expiry s.pools (materialize s a).master +
        reduction (materialize s a).master) := by
  have checked : Checked m s (plain m v.tip coins) [] :=
    ⟨.nil, List.nodup_nil, by simp [Frame.tags,Frame.batch,plain,collect,emptyPayment,stamps]⟩
  have schedule : Scheduled v (plain m v.tip coins) 0 :=
    ⟨rfl,rfl,.inl rfl,(prepared run).1,paid,rfl⟩
  exact .extend run checked (ordinary_progress hq (history hq run).invariant checked
    schedule (prepared run) rfl rfl)

/-- At the monetary-model boundary a continuation of any length exists.
No checkpoint awards or ordinary transactions are needed for this witness.
Full consensus block construction has additional requirements. -/
theorem arbitrary_extension {log xs removed} (hq : 2^254 ≤ q)
    (run : Branch m p log xs v s removed) (n : Nat) :
    ∃ ys zs w t lost, Branch m p (log ++ ys) (xs ++ zs) w t lost ∧
      ys.length = n ∧ zs.length = n := by
  induction n with
  | zero => exact ⟨[],[],v,s,removed,by simpa using run,rfl,rfl⟩
  | succ n ih =>
    obtain ⟨ys,zs,w,t,lost,path,lenY,lenZ⟩ := ih
    have ext := plain_step hq path [⟨n,.serial n,subsidy (nextHeight w.tip)⟩] rfl
    simp only [List.append_assoc] at ext
    exact ⟨_,_,_,_,_,ext,by simp [lenY], by simp [lenZ]⟩

end Renewal
