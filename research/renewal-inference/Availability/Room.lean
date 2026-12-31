import Availability.Failure

/-! A wallet can certify the whole remaining window without knowing which
old receipts will be renewed. Reserve the entire stock, the remaining
subsidies, and an aggregate allowance for any checkpoint awards. -/
namespace Renewal.Availability
open Xad
open OrdinalSerial (Frame materialize due)

/-- This condition reads only the prior public state and one total award budget. -/
def Room (v : Tape) (allowance : Nat) :=
  v.stock.hi + miningReserve v.tip + allowance ≤ retainedLimit

theorem pending (tip : Nat) :
    subsidy (nextHeight tip) + due (nextHeight tip) ≤ miningReserve tip := by
  by_cases wrap : tip = 7*period
  · subst tip; decide
  rw [nextHeight,if_neg wrap]
  unfold due miningReserve subsidy period
  repeat' first | omega | split

variable {F : Type} {q e budget : Nat} {s : State} {v : Tape} {f : Frame F}
variable {p : Policy} {ss : List Sheet}

/-- The non-capacity fields of Scheduled. No test on the proposed
balance, admission rule or public inference result occurs here. -/
structure Eligible (v : Tape) (f : Frame F) (e : Nat) : Prop where
  height : f.height = nextHeight v.tip
  earned : f.award = e
  allowed : f.award = 0 ∨ 20 ≤ f.award ∧ f.award ≤ maxProver
  miner : value f.miners + f.batch.burn = subsidy f.height + f.batch.fee
  prover : value f.provers = f.award

theorem safe_schedule (ready : Room v budget) (eligible : Eligible v f e)
    (fits : e ≤ budget) : Scheduled v f e := by
  have limit : retainedLimit ≤ capacity := by decide
  refine ⟨eligible.height,eligible.earned,eligible.allowed,?_,eligible.miner,eligible.prover⟩
  rw [eligible.earned]
  exact Nat.le_trans (Nat.add_le_add_left fits _) (Nat.le_trans ready limit)

theorem safe_gross {b : Notice} (ready : Room v budget)
    (height : b.height = nextHeight v.tip) (fits : b.extra ≤ budget) :
    (gross v b).hi + due b.height ≤ retainedLimit := by
  have cap : (gross v b).hi ≤ (stockBeforeCut v b).hi :=
    Nat.le_trans (Nat.min_le_right _ _) (Nat.sub_le _ _)
  have pay := pending v.tip
  rw [← height] at pay
  unfold Room at ready
  simp only [stockBeforeCut,Range.flow,Notice.issuance] at cap
  omega

theorem safe_admission (ready : Room v budget) (tr : Tracks v s)
    (h : Report q v s f ss) (eligible : Eligible v f e) (fits : e ≤ budget) :
    Audit p v (notice f ss) e :=
  (h.admit_iff tr (safe_schedule ready eligible fits)).mpr
    (.inr (.inl (safe_gross ready eligible.height (eligible.earned ▸ fits : f.award ≤ budget))))

theorem safe_next {b : Notice} (ready : Room v budget)
    (height : b.height = nextHeight v.tip) (fits : b.extra ≤ budget)
    (same : b.seal = false) : Room (install v b) (budget-b.extra) := by
  have next := reserve_moves v.tip
  rw [← height] at next
  obtain moves | close := next
  · unfold Room at *
    rw [installed_tip]
    simp only [install,same,Bool.false_eq_true,if_false,stockBeforeCut,Range.flow,Notice.issuance]
    omega
  · have yes : b.seal = true := decide_eq_true close.1
    exact False.elim (Bool.noConfusion (yes.symm.trans same))

/-- Prospective transactions and honest records, stopping at or before
the next cutoff. Only the numerical reports and independent payment
obligations are required. No Audit, Accepted or successful replay premise. -/
inductive Plan (q : Nat) (v : Tape) (s : State) :
    Nat → Families.Log → List (Block × Nat) → Tape → State → Bool → Prop
  | start : Plan q v s 0 [] [] v s false
  | add {paid log xs w t e} {f : Frame F} {ss} :
      Plan q v s paid log xs w t false →
      Report q w t f ss → Eligible w f e →
      Plan q v s (paid+e) (log ++ [(notice f ss,e)]) (xs ++ [(materialize t f,e)])
        (install w (notice f ss)) (advance t (materialize t f)) (notice f ss).seal

theorem window {paid log xs w t closed} (hq : 2^254 ≤ q) (tr : Tracks v s)
    (ready : Room v budget) (plan : Plan (F := F) q v s paid log xs w t closed)
    (fit : paid ≤ budget) (policy : Policy) :
    replay policy v log = some w ∧ Fast.replay policy (Fast.compact v) log = some (Fast.compact w) ∧
    Run q unrestricted s xs t ∧ Tracks w t ∧ (closed = false → Room w (budget-paid)) := by
  induction plan with
  | start => exact ⟨rfl,rfl,.start _,tr,fun _ => ready⟩
  | @add paid log xs w t e f ss _ h ok ih =>
    obtain ⟨earlier,_,ledger,track,room⟩ := ih (by omega)
    have inside := room rfl
    have audit := safe_admission (p := policy) inside track h ok (by omega)
    have path : replay policy v (log ++ [(notice f ss,e)]) = some (install w (notice f ss)) := by
      rw [pruned earlier]
      change (check policy w (notice f ss) e).bind some = _
      rw [check_ok.mpr ⟨audit,rfl⟩]
      rfl
    refine ⟨path,by rw [Fast.replay_eq,path]; rfl,.extend ledger (h.accepted track audit) trivial,
      h.install_step hq track audit,?_⟩
    intro no
    have eq : (notice f ss).extra = e := ok.earned
    have up := safe_next inside ok.height (by rw [eq]; omega) no
    rw [eq,Nat.sub_sub] at up
    exact up

theorem thresholds :
    retainedLimit - miningReserve period = 91136087137 ∧
    period*264000 - (retainedLimit - miningReserve period) = 102312863 ∧
    retainedLimit - miningReserve (2*period) = 180300887137 ∧
    retainedLimit - miningReserve (2*period) - maxProver = 180281533537 := by decide

end Renewal.Availability
