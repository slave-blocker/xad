import Xad.Arithmetic

/-! A graph-independent public monetary machine. Its inputs are the decoded
totals and the authorized checkpoint amount. The executable check concerns
only value, leaving evidence, timing, work and authorization to consensus. -/
namespace Xad

def nextHeight (tip : Nat) := if tip = 7 * period then 3 * period + 1 else tip + 1

def miningReserve (tip : Nat) : Nat :=
  if tip < 2 * period then (2 * period - tip) * 264000
  else (period - tip % period) * 6000

theorem next_in_range {tip : Nat} (h : tip ≤ 7 * period) :
    0 < nextHeight tip ∧ nextHeight tip ≤ 7 * period := by
  unfold nextHeight
  split
  · decide
  · omega

theorem tail_stays_tail {tip : Nat} (h : 2 * period ≤ tip) :
    2 * period < nextHeight tip ∧ subsidy (nextHeight tip) = 6000 := by
  have ht : 2 * period < nextHeight tip := by
    unfold nextHeight
    split
    · decide
    · omega
  exact ⟨ht, by simp [subsidy, show nextHeight tip ≠ 0 by omega, Nat.not_le.mpr ht]⟩

theorem next_reward_reserved (tip : Nat) :
    subsidy (nextHeight tip) ≤ miningReserve tip := by
  have hm := Nat.mod_lt tip (show 0 < period by decide)
  by_cases h : tip < 2 * period
  · have hh : tip ≠ 7 * period := by omega
    simp [nextHeight, hh, subsidy, miningReserve, h, show tip + 1 ≤ 2 * period by omega]
    omega
  · rw [(tail_stays_tail (Nat.le_of_not_lt h)).2]
    simp only [miningReserve, if_neg h]
    omega

structure Pools where
  tip : Nat
  prior : Nat
  current : Nat
  deriving DecidableEq, Repr

def Pools.stock (s : Pools) := s.prior + s.current

def Pools.valid (s : Pools) : Prop :=
  s.tip ≤ 7 * period ∧ s.stock + miningReserve s.tip ≤ capacity ∧
  (s.tip < period → s.prior = 0)

def genesis : Pools := ⟨0, 0, 0⟩

theorem genesis_valid : genesis.valid := by
  unfold Pools.valid Pools.stock genesis miningReserve capacity period
  decide

/-- All values are atoms. An eligible checkpoint payment is independently
checked by the caller and must agree with the recorded prover amount. -/
structure Master where
  height : Nat
  carry : Nat
  moved : Nat
  fees : Nat
  burn : Nat
  prover : Nat
  created : Nat
  deriving DecidableEq, Repr

def Master.issue (m : Master) := subsidy m.height + m.prover
def Master.seal (m : Master) := m.height % period = 0
instance (m : Master) : Decidable m.seal := inferInstanceAs (Decidable (m.height % period = 0))

def finish (s : Pools) (m : Master) : Pools :=
  if m.seal then ⟨m.height, min m.created retainedLimit, 0⟩
  else ⟨m.height, s.prior - m.moved, m.created⟩

def expiry (s : Pools) (m : Master) := if m.seal then s.prior - m.moved else 0
def reduction (m : Master) := if m.seal then m.created - retainedLimit else 0

def Monetary (s : Pools) (m : Master) (entitlement : Nat) : Prop :=
  m.height = nextHeight s.tip ∧
  m.prover = entitlement ∧ (m.prover = 0 ∨ 20 ≤ m.prover ∧ m.prover ≤ maxProver) ∧
  s.stock + miningReserve s.tip + m.prover ≤ capacity ∧
  m.carry = s.current ∧ m.moved ≤ s.prior ∧
  m.burn ≤ s.current ∧ m.burn ≤ m.fees ∧ m.fees ≤ m.carry + m.moved ∧
  m.created + m.burn = m.carry + m.moved + m.issue ∧
  (finish s m).stock + miningReserve m.height ≤ capacity

instance (s : Pools) (m : Master) (entitlement : Nat) :
    Decidable (Monetary s m entitlement) := by unfold Monetary; infer_instance

/-- An invalid transition yields no new state. -/
def propose (s : Pools) (m : Master) (entitlement : Nat) : Option Pools :=
  if Monetary s m entitlement then some (finish s m) else none

theorem accepts_iff (s : Pools) (m : Master) (e : Nat) :
    propose s m e = some (finish s m) ↔ Monetary s m e := by
  unfold propose
  split <;> simp_all

theorem rejected_iff (s : Pools) (m : Master) (e : Nat) :
    propose s m e = none ↔ ¬Monetary s m e := by
  unfold propose
  split <;> simp_all

theorem bad_credit_rejected (s : Pools) (m : Master) (e : Nat)
    (bad : m.created + m.burn ≠ m.carry + m.moved + m.issue) :
    propose s m e = none := by
  apply (rejected_iff _ _ _).mpr
  intro valid
  obtain ⟨_, _, _, _, _, _, _, _, _, correct, _⟩ := valid
  exact bad correct

theorem bad_carry_rejected (s : Pools) (m : Master) (e : Nat)
    (bad : m.carry ≠ s.current) : propose s m e = none := by
  apply (rejected_iff _ _ _).mpr
  intro valid
  obtain ⟨_, _, _, _, correct, _⟩ := valid
  exact bad correct

theorem overdraft_rejected (s : Pools) (m : Master) (e : Nat)
    (bad : m.moved > s.prior ∨ m.burn > s.current ∨ m.fees > m.carry + m.moved) :
    propose s m e = none := by
  apply (rejected_iff _ _ _).mpr
  intro valid
  obtain ⟨_, _, _, _, _, moved, burn, _, fee, _⟩ := valid
  omega

theorem finish_valid {s m e} (hs : Pools.valid s) (h : Monetary s m e) :
    (finish s m).valid := by
  obtain ⟨ht, _, hp⟩ := hs
  obtain ⟨height, _, _, _, _, _, _, _, _, _, reserveAfter⟩ := h
  have range := next_in_range ht
  have noOld : m.height < period → s.prior = 0 := by
    intro early
    apply hp
    unfold nextHeight at height
    split at height <;> omega
  have t : (finish s m).tip = m.height := by unfold finish; split <;> rfl
  unfold Pools.valid
  rw [t]
  refine ⟨by omega, reserveAfter, ?_⟩
  intro early
  have rem := Nat.mod_eq_of_lt early
  have mid : ¬m.seal := by unfold Master.seal; omega
  simp [finish, mid, noOld early]

/-- Every public debit and the pre-cut stock fit even before the losses.
The u128 equality used by the Rust node has ample headroom. -/
theorem word_bounds {s m e} (h : Monetary s m e) :
    s.stock + m.issue ≤ capacity ∧ m.carry + m.moved + m.issue < 2^64 ∧
    m.created ≤ capacity ∧ (finish s m).stock ≤ capacity ∧
    (finish s m).stock + m.burn + expiry s m + reduction m < 2^128 := by
  obtain ⟨height, _, _, room, carry, moved, burn, _, _, credit, after⟩ := h
  have next := next_reward_reserved s.tip
  rw [←height] at next
  have issued : m.issue = subsidy m.height + m.prover := rfl
  have cap : capacity = 184467440737 := rfl
  have stock : s.stock = s.prior + s.current := rfl
  unfold expiry reduction
  split <;> omega

/-- At the first seal expiry and reduction really are zero, as in close_period. -/
theorem first_seal {s m e} (hs : Pools.valid s) (h : Monetary s m e)
    (first : m.height = period) : expiry s m = 0 ∧ reduction m = 0 := by
  obtain ⟨height, _, _, room, carry, moved, _, _, _, credit, _⟩ := h
  have ht : s.tip < period := by
    unfold nextHeight at height
    split at height <;> omega
  have hp := hs.2.2 ht
  have small : m.created ≤ retainedLimit := by
    have low : s.tip < 2 * period := by omega
    have rate : subsidy m.height = 264000 := by rw [first]; decide
    unfold miningReserve at room
    rw [if_pos low] at room
    simp only [Master.issue, rate, Pools.stock, retainedLimit,
      capacity, reserve, maxProver, period] at room credit ht ⊢
    omega
  simp [expiry, reduction, hp, Nat.sub_eq_zero_of_le small]

/-- Conservation is a consequence of the debit checks, never their premise. -/
theorem stock_identity {s m e} (h : Monetary s m e) :
    s.stock + m.issue = (finish s m).stock + m.burn + expiry s m + reduction m := by
  obtain ⟨_, _, _, _, carry, moved, _, _, _, credit, _⟩ := h
  unfold Pools.stock finish expiry reduction
  split <;> simp only <;> omega

/-- Public value across every finite branch, including forks and repeated cuts. -/
inductive PublicRun : Pools → List (Master × Nat) → Pools → Nat → Nat → Prop
  | start (s) : PublicRun s [] s 0 0
  | extend {s t xs issued removed m e} :
      PublicRun s xs t issued removed → Monetary t m e →
      PublicRun s (xs ++ [(m,e)]) (finish t m) (issued + m.issue)
        (removed + m.burn + expiry t m + reduction m)

theorem public_history {s xs t issued removed} (run : PublicRun s xs t issued removed) :
    s.stock + issued = t.stock + removed ∧ (s.valid → t.valid) := by
  induction run with
  | start => simp
  | extend _ hm ih =>
    have step := stock_identity hm
    exact ⟨by omega, fun h => finish_valid (ih.2 h) hm⟩

end Xad
