import ReplaySets
import Progress

/-! A constraint verifier for the paid, burn-free specialization.
The public state contains two intervals, timing and issuance. There is
no sum over all possible splits. Monetary soundness is relative to true
spending and interval coverage. These are discharged separately. -/

namespace ZeroPools.Constraints
open Xad
open OrdinalSerial (due)

/-- The four numbers in the numerical envelope, plus public calendar.
M is the cumulative true renewal principal including fees. -/
structure Window where
  tip : Nat
  issued : Nat
  lowA : Nat
  highA : Nat
  lowM : Nat
  highM : Nat
  active : Bool
  deriving Repr, DecidableEq

structure Offer where
  height : Nat
  miner : Nat
  bonus : Nat
  fees : Nat
  solos : Nat
  low : Nat
  high : Nat
  deriving Repr, DecidableEq

variable {v : Window} {r : Offer} {p : Pools} {m d e : Nat}

def Tracks (v : Window) (p : Pools) (m : Nat) : Prop :=
  p.tip = v.tip ∧ p.current = v.issued + m ∧
  v.lowA ≤ p.prior + m ∧ p.prior + m ≤ v.highA ∧
  v.lowM ≤ m ∧ m ≤ v.highM ∧ (v.active = false → m = 0)

def Offer.issue (r : Offer) := subsidy r.height + r.bonus
def Offer.seal (r : Offer) := r.height % period = 0
instance (r : Offer) : Decidable r.seal := inferInstanceAs (Decidable (r.height % period = 0))

def live (v : Window) (r : Offer) := v.active || decide (r.solos ≠ 0)
def upper (v : Window) (r : Offer) := min v.highA (v.highM + r.high)
def lower (v : Window) (r : Offer) := v.lowM + r.low

def haircut (v : Window) (r : Offer) :=
  if r.seal ∧ live v r = false then v.issued + r.issue - retainedLimit else 0

def notice (v : Window) (r : Offer) : Notice :=
  ⟨r.height, r.fees, r.miner, r.bonus, haircut v r⟩

/-- Only what is needed from the public comparisons. Entitlement comes
from verified history. A positive family cannot be called a quiet step. -/
structure Allowed (v : Window) (r : Offer) (earned : Nat) : Prop where
  next : r.height = nextHeight v.tip
  payout : r.miner = subsidy r.height + r.fees
  award : r.bonus = earned
  size : r.bonus = 0 ∨ 20 ≤ r.bonus ∧ r.bonus ≤ maxProver
  reserve : v.highA + v.issued + miningReserve v.tip + r.bonus ≤ capacity
  quiet : r.solos = 0 → r.high = 0
  guard : live v r = true →
    v.issued + r.issue + upper v r + due r.height ≤ retainedLimit

def advance (v : Window) (r : Offer) : Window :=
  if r.seal then
    ⟨r.height, 0, v.issued + r.issue + lower v r - haircut v r,
      v.issued + r.issue + upper v r - haircut v r, 0, 0, false⟩
  else
    ⟨r.height, v.issued + r.issue, max v.lowA (lower v r), v.highA,
      lower v r, upper v r, live v r⟩

def migrate (r : Offer) (m d : Nat) := if r.seal then 0 else m + d

/-- This clipping is valid because the inputs have already been funded.
Dropping the spending premise would make the second inequality invalid. -/
theorem clipped (track : Tracks v p m) (covered : r.low ≤ d ∧ d ≤ r.high)
    (spent : d ≤ p.prior) : lower v r ≤ m + d ∧ m + d ≤ upper v r := by
  unfold Tracks at track
  unfold lower upper
  omega

/-- A sufficient regime in which a public cap works for all eligible
renewals, even if the new ring limits say nothing about their values. -/
theorem no_extra_proof (room : v.highA + v.issued + r.issue + due r.height ≤ retainedLimit) :
    v.issued + r.issue + upper v r + due r.height ≤ retainedLimit := by
  unfold upper
  omega

theorem quiet_total (track : Tracks v p m) (ok : Allowed v r e)
    (covered : r.low ≤ d ∧ d ≤ r.high) (off : live v r = false) : m + d = 0 := by
  simp [live] at off
  have := ok.quiet off.2
  have := track.2.2.2.2.2.2 off.1
  omega

/-- The arithmetic reserve in the parent covers the next reward, the
post-state reserve and any late clipping, including the wrap at 7N. -/
theorem remaining (step : r.height = nextHeight p.tip)
    (room : p.stock + miningReserve p.tip + r.bonus ≤ capacity) (spent : d ≤ p.prior) :
    (finish p (build p (notice v r) d)).stock + miningReserve r.height ≤ capacity := by
  rcases Renewal.reserve_moves p.tip with move | closing
  · rw [← step] at move
    unfold Pools.stock at room
    unfold finish
    split <;> simp only [Pools.stock,build,notice] <;> omega
  · rw [← step] at closing
    have cut : (build p (notice v r) d).seal := closing.1
    rw [finish, if_pos cut]
    simp only [Pools.stock, Nat.add_zero]
    omega

/-- The two public payments and the previous account equations force
the correct integer transition and a unique public reduction. -/
theorem accepted (track : Tracks v p m) (ok : Allowed v r e)
    (covered : r.low ≤ d ∧ d ≤ r.high) (spent : d ≤ p.prior)
    (fees : r.fees ≤ p.current + d) : good p (notice v r) e d := by
  have next : r.height = nextHeight p.tip := track.1.symm ▸ ok.next
  have room : p.stock + miningReserve p.tip + r.bonus ≤ capacity := by
    have := ok.reserve
    rw [track.1]
    unfold Pools.stock
    unfold Tracks at track
    omega
  refine ⟨⟨next,ok.award,ok.size,room,rfl,spent,
    Nat.zero_le _,Nat.zero_le _,fees,?_,remaining next room spent⟩,ok.payout,?_⟩
  · simp only [build, notice, Master.issue, Nat.add_zero, Nat.add_assoc]
  · have eq : p.current = v.issued + m := track.2.1
    change reduction (build p (notice v r) d) = haircut v r
    by_cases cut : r.seal
    · have h : (build p (notice v r) d).seal := cut
      rw [reduction, if_pos h]
      by_cases run : live v r = true
      · have limit := ok.guard run
        have := clipped track covered spent
        simp only [haircut, run, Bool.true_eq_false, and_false, if_false, build, notice,
          Offer.issue] at limit ⊢
        omega
      · have off := Bool.eq_false_iff.mpr run
        have := quiet_total track ok covered off
        rw [haircut, if_pos ⟨cut,off⟩]
        simp only [build, notice, Offer.issue]
        omega
    · have h : ¬ (build p (notice v r) d).seal := cut
      simp only [reduction, if_neg h, haircut, cut, false_and, if_false]

theorem moved_forward (track : Tracks v p m) (ok : Allowed v r e)
    (covered : r.low ≤ d ∧ d ≤ r.high) (spent : d ≤ p.prior)
    (fees : r.fees ≤ p.current + d) :
    Tracks (advance v r) (finish p (build p (notice v r) d)) (migrate r m d) := by
  have limits := clipped track covered spent
  have same := (accepted track ok covered spent fees).2.2
  have eq : p.current = v.issued + m := track.2.1
  by_cases cut : r.seal
  · have h : (build p (notice v r) d).seal := cut
    rw [reduction, if_pos h] at same
    change p.current + d + subsidy r.height + r.bonus - retainedLimit = haircut v r at same
    rw [advance, if_pos cut, finish, if_pos h, migrate, if_pos cut]
    simp only [Tracks, build, notice, Offer.issue, Nat.add_zero]
    exact ⟨trivial,trivial,by omega,by omega,Nat.le_refl _,Nat.le_refl _,fun _ => trivial⟩
  · have h : ¬ (build p (notice v r) d).seal := cut
    have quiet : live v r = false → m + d = 0 := quiet_total track ok covered
    rw [advance, if_neg cut, finish, if_neg h, migrate, if_neg cut]
    simp only [Tracks, build, notice, Offer.issue]
    unfold Tracks at track
    exact ⟨trivial,by omega,by omega,by omega,limits.1,limits.2,quiet⟩

/-- Coverage and funding are independent of whether the public gate said yes. -/
inductive Replay : Window → Pools → Nat → Nat → Nat → Prop
  | start : Replay ⟨0,0,0,0,0,0,false⟩ genesis 0 0 0
  | step {v p m issued losses r e d} :
    Replay v p m issued losses → Allowed v r e →
    r.low ≤ d ∧ d ≤ r.high → d ≤ p.prior → r.fees ≤ p.current + d →
    Replay (advance v r) (finish p (build p (notice v r) d)) (migrate r m d)
      (issued + subsidy r.height + e)
      (losses + expiry p (build p (notice v r) d) + haircut v r)

/-- A bounded number of interval endpoints suffices for arbitrary length
when charged values and the interpreted receipts obey the premises. -/
theorem conservation {issued losses : Nat} (run : Replay v p m issued losses) :
    Tracks v p m ∧ p.valid ∧ issued = p.stock + losses := by
  induction run with
  | start => exact ⟨by simp [Tracks,genesis],genesis_valid,rfl⟩
  | @step w s x paid lost a reward gross _ ok hit spent fees ih =>
    have pass := accepted ih.1 ok hit spent fees
    refine ⟨moved_forward ih.1 ok hit spent fees, finish_valid ih.2.1 pass.1, ?_⟩
    have law := stock_identity pass.1
    have award : a.bonus = reward := ok.award
    have haircutEq : reduction (build s (notice w a) gross) = haircut w a := pass.2.2
    have issue : (build s (notice w a) gross).issue = subsidy a.height + a.bonus := rfl
    have zero : (build s (notice w a) gross).burn = 0 := rfl
    have := ih.2.2
    omega

section Credits
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
  [Scalar.Laws F] {q : Nat} {enc : Encoding F q} {s : Independent.Book}
  {b : Independent.Body}

/-- Distinct, bound, unconsumed sources discharge the two funding
premises. No opening keeper or list of payment splits enters the gate. -/
theorem signed_step (hq : 2^254 ≤ q) (sync : linked s p)
    (paid : Independent.Admit enc s b e) (clean : b.batch.burn = 0)
    (height : b.height = r.height) (fees : b.batch.fee = r.fees)
    (track : Tracks v p m) (ok : Allowed v r e)
    (hit : r.low ≤ b.batch.moved ∧ b.batch.moved ≤ r.high) :
    let a := build p (notice v r) b.batch.moved
    good p (notice v r) e b.batch.moved ∧
    Tracks (advance v r) (finish p a) (migrate r m b.batch.moved) ∧
    linked (Independent.step s b a.created) (finish p a) ∧
    s.live + a.issue = (Independent.step s b a.created).live +
        Independent.expires s b + Independent.haircut s b a.created ∧
    value b.rewards = r.miner + r.bonus := by
  obtain ⟨old,_,_,charge⟩ := Independent.charges hq sync.2.1 paid
  have prior := sync.2.2.1
  have spent : b.batch.moved ≤ p.prior := by omega
  rw [fees,sync.2.2.2] at charge
  have yes := accepted track ok hit spent charge
  exact ⟨yes,moved_forward track ok hit spent charge,
    credit_step hq sync paid clean height fees yes⟩

end Credits

/-- Interpret the range proof as giving a word and the commitment
binding as giving a scalar equality. Lifting that equality is arithmetic. -/
def Slack (q a b : Nat) := ∃ z, z < 2^64 ∧ a % q = (b + z) % q

theorem word_slack {q a b : Nat} (size : 2^254 ≤ q)
    (left : a ≤ 4 * capacity) (right : b ≤ 2^128) :
    Slack q a b ↔ b ≤ a := by
  have cap : capacity = 184467440737 := rfl
  constructor
  · rintro ⟨z,word,eq⟩
    have := lift_eq (m := q) (x := a) (y := b+z) (by omega) (by omega) eq
    omega
  · intro h
    exact ⟨a-b,by omega,congrArg (fun x => x % q) (by omega : a = b + (a-b))⟩

theorem solo_bounds {q d f u : Nat} (size : 2^254 ≤ q)
    (gross : d < 2^65) (fee : f < capacity) (limit : u ≤ capacity) :
    Slack q d (f+1) ∧ Slack q u d ↔ f < d ∧ d ≤ u := by
  have cap : capacity = 184467440737 := rfl
  rw [word_slack (a := u) size (by omega) (by omega)]
  by_cases fit : d ≤ u
  · rw [word_slack (a := d) size (by omega) (by omega)]
    omega
  · simp [fit]

/-- The private comparison requires four simultaneous slacks. Signed
payments establish nonnegative debits and cover each solo's own fee.
An authenticated reward history determines the two ceilings. -/
structure Exact where
  oldLock : Nat
  newLock : Nat
  ordinary : Nat
  solo : Nat
  issue : Nat
  stockLimit : Nat
  carryLimit : Nat

def four (q : Nat) (p : Pools) (d : Nat) (c : Exact) : Prop :=
  Slack q p.prior (d + c.oldLock) ∧
  Slack q p.current (c.newLock + c.ordinary) ∧
  Slack q c.stockLimit p.stock ∧
  Slack q c.carryLimit (p.current + d + c.issue)

theorem four_iff {q : Nat} {c : Exact} (size : 2^254 ≤ q)
    (prior : p.stock ≤ capacity) (stock : c.stockLimit ≤ capacity)
    (carry : c.carryLimit ≤ capacity) (issue : c.issue ≤ capacity)
    (gross : d < 2^97) (old : c.oldLock < 2^104) (now : c.newLock < 2^104)
    (fees : c.ordinary ≤ capacity) :
    four q p d c ↔
      d + c.oldLock ≤ p.prior ∧ c.newLock + c.ordinary ≤ p.current ∧
      p.stock ≤ c.stockLimit ∧ p.current + d + c.issue ≤ c.carryLimit := by
  have cap : capacity = 184467440737 := rfl
  have total : p.stock = p.prior + p.current := rfl
  unfold four
  rw [word_slack size (by omega) (by omega), word_slack size (by omega) (by omega),
    word_slack size (by omega) (by omega), word_slack size (by omega) (by omega)]

/-- A fee is an already funded transfer. Neither the old nor the new
pool absorbs a third award for the conservation proof. -/
theorem payouts {c : Exact} {miner minerBase prover : Nat}
    (earned : miner = minerBase + c.ordinary + c.solo)
    (issue : c.issue = minerBase + prover)
    (old : d + c.oldLock ≤ p.prior) (now : c.newLock + c.ordinary ≤ p.current)
    (solo : c.solo ≤ d) :
    (p.prior - d) + (p.current - c.ordinary) + (d - c.solo) + miner + prover =
      p.stock + c.issue := by
  unfold Pools.stock
  omega

end ZeroPools.Constraints
