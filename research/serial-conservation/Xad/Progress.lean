import Xad.Audit

/-! Arithmetic progress, independently of transaction availability.
For every valid public state there is a monetary successor at zero extra
checkpoint entitlement. This is not a network or mining liveness claim. -/
namespace Xad

def idleMaster (s : Pools) : Master :=
  let n := nextHeight s.tip
  ⟨n, s.current, 0, 0, 0, 0, s.current + subsidy n⟩

theorem next_mod {tip : Nat} (unsealed : nextHeight tip % period ≠ 0) :
    nextHeight tip % period = tip % period + 1 := by
  by_cases wrap : tip = 7 * period
  · subst tip
    decide
  · rw [nextHeight, if_neg wrap, ← Nat.mod_add_mod]
    rw [nextHeight, if_neg wrap, ← Nat.mod_add_mod] at unsealed
    have le := Nat.mod_lt tip (show 0 < period by decide)
    have lt : tip % period + 1 < period := by
      by_cases endNow : tip % period + 1 = period
      · rw [endNow, Nat.mod_self] at unsealed
        contradiction
      · omega
    exact Nat.mod_eq_of_lt lt

theorem reserve_decreases {tip : Nat} (unsealed : nextHeight tip % period ≠ 0) :
    subsidy (nextHeight tip) + miningReserve (nextHeight tip) = miningReserve tip := by
  by_cases high : tip < 2 * period
  · have noWrap : tip ≠ 7 * period := by omega
    have low : tip + 1 < 2 * period := by
      rw [nextHeight, if_neg noWrap] at unsealed
      by_cases last : tip + 1 = 2 * period
      · rw [last] at unsealed
        exact False.elim (unsealed (by decide))
      · omega
    simp [nextHeight, noWrap, subsidy, Nat.le_of_lt low, miningReserve, high, low]
    omega
  · obtain ⟨after, rate⟩ := tail_stays_tail (Nat.le_of_not_lt high)
    have le := Nat.mod_lt tip (show 0 < period by decide)
    rw [rate, miningReserve, if_neg (by omega), next_mod unsealed, miningReserve, if_neg high]
    omega

theorem reserve_before_tail {tip : Nat} (h : nextHeight tip < 2 * period) :
    subsidy (nextHeight tip) + miningReserve (nextHeight tip) = miningReserve tip := by
  have early : tip < 2 * period := by
    by_cases small : tip < 2 * period
    · exact small
    · have := (tail_stays_tail (Nat.le_of_not_lt small)).1
      omega
  have noWrap : tip ≠ 7 * period := by omega
  rw [nextHeight, if_neg noWrap] at h ⊢
  simp [subsidy, Nat.le_of_lt h, miningReserve, early, h]
  omega

theorem room_at_regular_step {s : Pools} (hs : s.valid)
    (step : subsidy (nextHeight s.tip) + miningReserve (nextHeight s.tip) = miningReserve s.tip) :
    s.prior + (idleMaster s).created + miningReserve (idleMaster s).height ≤ capacity := by
  change s.prior + (s.current + subsidy (nextHeight s.tip)) +
    miningReserve (nextHeight s.tip) ≤ capacity
  rw [← Nat.add_assoc, Nat.add_assoc, step]
  exact hs.2.1

theorem late_seal_room {m : Master} {s : Pools} (cut : m.seal)
    (late : ¬m.height < 2 * period) :
    (finish s m).stock + miningReserve m.height ≤ capacity := by
  have endPeriod : m.height % period = 0 := cut
  rw [finish, if_pos cut, miningReserve, if_neg late, endPeriod, Nat.sub_zero]
  change min m.created retainedLimit + 0 + period * 6000 ≤ capacity
  rw [Nat.add_zero]
  exact Nat.le_trans (Nat.add_le_add_right (Nat.min_le_right _ _) _)
    (show retainedLimit + period * 6000 ≤ capacity by decide)

theorem idle_room {s : Pools} (hs : s.valid) :
    (finish s (idleMaster s)).stock + miningReserve (idleMaster s).height ≤ capacity := by
  by_cases cut : (idleMaster s).seal
  · by_cases early : (idleMaster s).height < 2 * period
    · have prior := room_at_regular_step hs (reserve_before_tail early)
      rw [finish, if_pos cut]
      change min (idleMaster s).created retainedLimit + 0 + _ ≤ capacity
      rw [Nat.add_zero]
      exact Nat.le_trans (Nat.add_le_add_right (Nat.le_trans (Nat.min_le_left _ _)
        (Nat.le_add_left _ s.prior)) _) prior
    · exact late_seal_room cut early
  · have prior := room_at_regular_step hs (reserve_decreases cut)
    rw [finish, if_neg cut]
    change s.prior - 0 + (idleMaster s).created + _ ≤ capacity
    rw [Nat.sub_zero]
    exact prior

theorem idle_valid {s : Pools} (hs : s.valid) : Monetary s (idleMaster s) 0 := by
  refine ⟨rfl,rfl,.inl rfl,?_,rfl,Nat.zero_le _,Nat.zero_le _,Nat.zero_le _,Nat.zero_le _,
    ?_,idle_room hs⟩
  · simpa only [idleMaster, Nat.add_zero] using hs.2.1
  · simp [idleMaster, Master.issue]

/-- Every valid state rejects a one-atom excess and can immediately take
a valid proposal with no transfers or checkpoint claim. -/
theorem one_atom_then_continue {s : Pools} (hs : s.valid) :
    let m := idleMaster s
    let bad := {m with created := m.created + 1}
    propose s bad 0 = none ∧ tryMaster s bad 0 = s ∧
      propose (tryMaster s bad 0) m 0 = some (finish s m) := by
  dsimp only
  have bad : ¬Monetary s {idleMaster s with created := (idleMaster s).created + 1} 0 := by
    intro ok
    obtain ⟨_,_,_,_,_,_,_,_,_,eq,_⟩ := ok
    simp [idleMaster, Master.issue] at eq
  exact ⟨(rejected_iff _ _ _).mpr bad, refused_unchanged bad,
    next_can_succeed bad (idle_valid hs)⟩

/-- Rewards are represented by their total here. Slot layout is a
separate consensus check. No transaction or graph witness is required. -/
def idleBlock (s : State) : Block :=
  let h := idleMaster s.pools
  ⟨h, [], [⟨h.height, .serial h.height, h.issue⟩]⟩

theorem idle_verified {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    {q} (m : Encoding F q) {s} (hs : Sound s) :
    Verified m s (idleBlock s) 0 := by
  refine ⟨idle_valid hs.valid, by simp [idleBlock], ?_, ?_, rfl,rfl,rfl,?_⟩
  · simp [idleBlock, Block.tags, Block.picks, Block.batch, stamps, collect, emptyPayment]
  · simp [idleBlock, Block.tags, Block.picks, Block.batch, stamps, collect, emptyPayment]
  · simp [idleBlock, idleMaster, value]

theorem any_length {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q} (m : Encoding F q) (hq : 2^254 ≤ q) (n : Nat) :
    ∃ xs t, VerifiedRun m xs t ∧ xs.length = n := by
  induction n with
  | zero => exact ⟨[],initial,.start,rfl⟩
  | succ n ih =>
    obtain ⟨xs,t,run,len⟩ := ih
    have ht := all_prefixes_sound hq initial_sound (to_run hq run)
    exact ⟨_,_,.extend run (idle_verified m ht), by simp [len]⟩

end Xad
