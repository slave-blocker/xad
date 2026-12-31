import Core
import Xad.Progress

/-! Integer audit of public deltas. A window contains events only,
newest first. Gross and remaining balances can be recomputed on demand. -/
namespace Independent
open Xad

structure Flow where
  height : Nat
  prover : Nat
  moved : Nat
  fees : Nat
  burn : Nat
  deriving DecidableEq

def Body.flow (b : Body) : Flow :=
  ⟨b.height, b.prover, b.batch.moved, b.batch.fee, b.batch.burn⟩

def project (a : Master) : Flow := ⟨a.height, a.prover, a.moved, a.fees, a.burn⟩

def Flow.credit (f : Flow) (carry : Nat) :=
  carry + f.moved + (subsidy f.height + f.prover) - f.burn

def expand (p : Pools) (f : Flow) : Master :=
  ⟨f.height, p.current, f.moved, f.fees, f.burn, f.prover, f.credit p.current⟩

theorem project_expand (p f) : project (expand p f) = f := rfl

/-- Only one dynamic issuance test remains in full validation. -/
def Room (p : Pools) (award : Nat) :=
  p.stock + miningReserve p.tip + award ≤ capacity

/-- Audit without private inputs. Full validation will derive the last
four tests from exact evidence and the registration rule. -/
def Audit (p : Pools) (f : Flow) (earned : Nat) : Prop :=
  f.height = nextHeight p.tip ∧ f.prover = earned ∧
  (f.prover = 0 ∨ 20 ≤ f.prover ∧ f.prover ≤ maxProver) ∧ Room p f.prover ∧
  f.moved ≤ p.prior ∧ f.burn ≤ p.current ∧ f.burn ≤ f.fees ∧
  f.fees ≤ p.current + f.moved

instance (p f e) : Decidable (Audit p f e) := by unfold Audit Room; infer_instance

theorem audited {p f e} (h : Audit p f e) : Monetary p (expand p f) e := by
  obtain ⟨height, auth, size, room, moved, burn, fee, funds⟩ := h
  have eq : (expand p f).created + f.burn =
      p.current + f.moved + (expand p f).issue := by
    simp only [expand, Flow.credit, Master.issue]
    omega
  refine ⟨height, auth, size, room, rfl, moved, burn, fee, funds, eq, ?_⟩
  by_cases regular : f.height < 2 * period ∨ f.height % period ≠ 0
  · rw [height] at regular
    have rate := regular.elim reserve_before_tail reserve_decreases
    rw [← height] at rate
    unfold Room Pools.stock at room
    simp only [Master.issue, expand] at eq
    unfold finish Pools.stock
    split <;> simp only [expand] <;> omega
  · have cut : (expand p f).seal := by
      change f.height % period = 0
      exact Decidable.byContradiction (fun h => regular (.inr h))
    exact late_seal_room cut (fun early => regular (.inl early))

theorem audit_iff (p : Pools) (a : Master) (e : Nat) :
    Monetary p a e ↔ Audit p (project a) e ∧ expand p (project a) = a := by
  constructor
  · rintro ⟨height, auth, size, room, carry, moved, burn, fee, funds, eq, _⟩
    refine ⟨⟨height, auth, size, room, moved, burn, fee, ?_⟩, ?_⟩
    · rw [carry] at funds
      exact funds
    · cases a
      simp only [Master.issue] at eq
      simp [expand, project, Flow.credit]
      dsimp only at carry eq
      omega
  · rintro ⟨ok, eq⟩
    exact eq ▸ audited ok

def net : List Flow → Nat
  | [] => 0
  | f :: fs => f.credit (net fs)

structure Window where
  tip : Nat
  previous : List Flow
  recent : List Flow
  deriving DecidableEq

def empty : Window := ⟨0, [], []⟩

def Window.read (w : Window) : Pools :=
  ⟨w.tip, min (net w.previous) retainedLimit - total Flow.moved w.recent, net w.recent⟩

def push (w : Window) (f : Flow) : Window :=
  if f.height % period = 0 then ⟨f.height, f :: w.recent, []⟩
  else ⟨f.height, w.previous, f :: w.recent⟩

theorem read_push (w f) : (push w f).read = finish w.read (expand w.read f) := by
  by_cases cut : f.height % period = 0
  · simp [push, cut, Window.read, finish, Master.seal, expand, net]
  · simp only [push, if_neg cut, Window.read, finish, Master.seal, expand, net,
      total_cons, Nat.sub_sub, Nat.add_comm (total Flow.moved w.recent)]

/-- The suffix after a seal cannot distinguish older event logs.
This statement concerns audit state, not checkpoint authenticity. -/
theorem forget_older (w v : Window) (same : w.recent = v.recent)
    (f : Flow) (cut : f.height % period = 0) (suffix : List Flow) :
    suffix.foldl push (push w f) = suffix.foldl push (push v f) := by
  simp [push, cut, same]

def checkFlow (w : Window) (f : Flow) (e : Nat) : Option Window :=
  if Audit w.read f e then some (push w f) else none

theorem public_step (w : Window) (f : Flow) (e : Nat) :
    (checkFlow w f e).map Window.read = propose w.read (expand w.read f) e := by
  have iff : Monetary w.read (expand w.read f) e ↔ Audit w.read f e := by
    rw [audit_iff, project_expand]
    simp
  simp only [checkFlow, propose, iff]
  split <;> simp [read_push]

end Independent
