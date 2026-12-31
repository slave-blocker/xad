import Core
import Xad.Progress

/-! A deliberately different schedule. It demonstrates that a live cap
can be enforced without computing a balance, even at a cut. -/
namespace Independent
open Xad

def blocksLeft (tip : Nat) :=
  if tip < 2 * period then 2 * period - tip else period - tip % period

def scheduled (tip : Nat) := miningReserve tip + blocksLeft tip * 56

def Fixed (x : Entry) : Prop :=
  x.earned ≤ 56 ∧ x.gross = if x.body.height < 2 * period then 0 else capacity

theorem countdown {tip : Nat}
    (regular : nextHeight tip < 2 * period ∨ nextHeight tip % period ≠ 0) :
    subsidy (nextHeight tip) + 56 + scheduled (nextHeight tip) = scheduled tip := by
  have rate := regular.elim reserve_before_tail reserve_decreases
  have left : blocksLeft (nextHeight tip) + 1 = blocksLeft tip := by
    by_cases early : tip < 2 * period
    · have ordinary : nextHeight tip = tip + 1 := if_neg (by omega)
      have next : nextHeight tip < 2 * period := by
        rcases regular with h | h
        · exact h
        · have ne : nextHeight tip ≠ 2 * period := fun eq => h (by rw [eq]; decide)
          omega
      simp only [blocksLeft, if_pos early, if_pos next]
      omega
    · have late := (tail_stays_tail (Nat.le_of_not_lt early)).1
      have unsealed := regular.resolve_left (by omega)
      have lt := Nat.mod_lt (nextHeight tip) (show 0 < period by decide)
      rw [blocksLeft, if_neg (by omega), blocksLeft, if_neg early]
      have := next_mod unsealed
      omega
  unfold scheduled
  omega

theorem always_reserved (tip : Nat) : subsidy (nextHeight tip) + 56 ≤ scheduled tip := by
  have := next_reward_reserved tip
  have left : 1 ≤ blocksLeft tip := by
    have := Nat.mod_lt tip (show 0 < period by decide)
    unfold blocksLeft
    split <;> omega
  unfold scheduled
  omega

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable [Scalar.Laws F] {q : Nat} {m : Encoding F q} {s : Book}

theorem calendar_step (hq : 2^254 ≤ q) {x : Entry} (hs : CoveredBook s)
    (bound : s.live + scheduled s.tip ≤ capacity) (ok : Admit m s x.body x.earned)
    (policy : Fixed x) :
    (step s x.body x.gross).live + scheduled x.body.height ≤ capacity := by
  have award := policy.1
  have amount : x.body.issue ≤ subsidy (nextHeight s.tip) + 56 := by
    rw [Body.issue, ok.height, ok.authorized]
    omega
  by_cases regular : x.body.height < 2 * period ∨ x.body.height % period ≠ 0
  · have eq := exact_step hq hs ok x.gross
    rw [ok.height] at regular ⊢
    have := countdown regular
    omega
  · have late : ¬ x.body.height < 2 * period := fun h => regular (.inl h)
    have endPeriod : x.body.height % period = 0 := by
      apply Decidable.byContradiction
      intro nonzero
      exact regular (.inr nonzero)
    have cut : x.body.seal := endPeriod
    have available := always_reserved s.tip
    obtain ⟨old, now, _⟩ := charges hq hs ok
    have pre : value (newRest s x.body).left ≤ capacity := by
      unfold Book.live at bound
      omega
    have post : value (roll (newRest s x.body) capacity).left ≤ retainedLimit := by
      simp only [roll, value, total_map, scaled]
      exact Nat.le_trans (cut_total Coin.atoms _ pre) (Nat.min_le_right _ _)
    have reset : scheduled x.body.height = reserve := by
      simp only [scheduled, miningReserve, blocksLeft, if_neg late, endPeriod, Nat.sub_zero]
      decide
    rw [step, if_pos cut, policy.2, if_neg late, reset]
    change value (roll (newRest s x.body) capacity).left + 0 + reserve ≤ capacity
    have : retainedLimit + reserve = capacity := by decide
    omega

theorem calendar_cap (hq : 2^254 ≤ q) {xs losses} (run : Path m start xs s losses)
    (policy : ∀ x ∈ xs, Fixed x) :
    s.live + scheduled s.tip ≤ capacity := by
  induction run with
  | nil => decide
  | @snoc xs t losses x prev ok ih =>
    have bound := ih (fun y hy => policy y (List.mem_append.mpr (.inl hy)))
    have cov := (conservation hq start_covered prev).1
    have tip : (step t x.body x.gross).tip = x.body.height := by unfold step; split <;> rfl
    rw [tip]
    exact calendar_step hq cov bound ok (policy x (by simp))

end Independent
