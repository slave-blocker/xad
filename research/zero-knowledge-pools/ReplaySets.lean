import Core
import Capacity.Room

/-! A public set of possibilities, not a secret accumulator. D records any
extra correlations. Scenario generation and coverage are separate obligations.
The same numerical checker can test actual gross or reserved gross, but a
proof relating the result to credits below requires the actual gross. -/
namespace ZeroPools
open Xad

structure Notice where
  height : Nat
  fees : Nat
  miner : Nat
  prover : Nat
  loss : Nat
  deriving Repr

def build (p : Pools) (n : Notice) (d : Nat) : Master :=
  ⟨n.height,p.current,d,n.fees,0,n.prover,p.current+d+subsidy n.height+n.prover⟩

def good (p : Pools) (n : Notice) (e d : Nat) : Prop :=
  Monetary p (build p n d) e ∧ n.miner = subsidy n.height + n.fees ∧
  reduction (build p n d) = n.loss

instance (p n e d) : Decidable (good p n e d) := by unfold good; infer_instance

abbrev Frontier (D : Type) := List (Pools × D)
abbrev Expand (D : Type) := Pools × D → List (Nat × D)

variable {D : Type} {states : Frontier D} {n : Notice} {e d : Nat} {next : Expand D}
  {p : Pools} {i j : D}

def alternatives (states : Frontier D) (next : Expand D) :=
  states.bind fun s => (next s).map fun a => (s.1,a)

def audit (states : Frontier D) (n : Notice) (e : Nat) (next : Expand D) :
    Option (Frontier D) :=
  let rows := alternatives states next
  if !rows.isEmpty && rows.all (fun r => decide (good r.1 n e r.2.1)) then
    some (rows.map fun r => (finish r.1 (build r.1 n r.2.1),r.2.2))
  else none

/-- Every covered interpretation passes all monetary tests and survives.
No pruning by the very test under audit. -/
theorem survives {out : Frontier D} (ok : audit states n e next = some out)
    (parent : (p,i) ∈ states) (cover : (d,j) ∈ next (p,i)) :
    good p n e d ∧ (finish p (build p n d),j) ∈ out := by
  have row : (p,d,j) ∈ alternatives states next :=
    List.mem_bind.mpr ⟨(p,i),parent,List.mem_map.mpr ⟨(d,j),cover,rfl⟩⟩
  simp only [audit] at ok
  split at ok
  · next valid =>
      have all := List.all_eq_true.mp (Bool.and_eq_true _ _ |>.mp valid).2
      have test := of_decide_eq_true (all _ row)
      rw [← Option.some.inj ok]
      exact ⟨test,List.mem_map.mpr ⟨_,row,rfl⟩⟩
  · contradiction

/-- The gate is complete for universal monetary validity of a nonempty
enumeration. This does not promise that arbitrary applicants fit. -/
theorem succeeds (nonempty : alternatives states next ≠ []) :
    (∃ out, audit states n e next = some out) ↔
      ∀ r ∈ alternatives states next, good r.1 n e r.2.1 := by
  have ne : (alternatives states next).isEmpty = false := by
    cases eq : alternatives states next
    · contradiction
    · rfl
  simp [audit,ne,List.all_eq_true]

/-- Every real debit is among the extensions of its actual parent.
No hypothesis here requires the debit to be affordable. -/
inductive Trace (root : D) : Frontier D → Pools → D → Nat → Nat → Prop
  | start : Trace root [(genesis,root)] genesis root 0 0
  | more {xs p i issued lost n e next out d j} :
      Trace root xs p i issued lost →
      audit xs n e next = some out → (d,j) ∈ next (p,i) →
      Trace root out (finish p (build p n d)) j
        (issued + subsidy n.height + e) (lost + expiry p (build p n d) + n.loss)

/-- No cryptographic or payment premise. Counts backing and backing losses.
The external entitlement e must independently be correct. -/
theorem public_bound {root : D} {issued lost : Nat}
    (path : Trace root states p i issued lost) :
    (p,i) ∈ states ∧ p.valid ∧ issued = p.stock + lost := by
  induction path with
  | start => exact ⟨by simp,genesis_valid,rfl⟩
  | @more xs s tag paid losses b earned expand out move target _ ok cover ih =>
    obtain ⟨⟨money,_,cut⟩,mem⟩ := survives ok ih.1 cover
    refine ⟨mem,finish_valid ih.2.1 money,?_⟩
    have eq := stock_identity money
    have award : b.prover = earned := money.2.1
    have issue : (build s b move).issue = subsidy b.height + b.prover := rfl
    have zero : (build s b move).burn = 0 := rfl
    have := ih.2.2
    omega

/-- An accepted reduction is sufficient to price every surviving slot
even when the gross is not unique. -/
theorem common_price (h : good p n e d) (x : Nat) (closing : n.height % period = 0) :
    cutAmount (build p n d).created x = cutAmount (retainedLimit + n.loss) x := by
  have eq := h.2.2
  rw [reduction,if_pos (show (build p n d).seal from closing)] at eq
  by_cases small : (build p n d).created ≤ retainedLimit
  · rw [cutAmount,if_pos small,cutAmount,if_pos (by omega)]
  · rw [show retainedLimit + n.loss = (build p n d).created by omega]

/- Attach actual unconsumed credits. The interpreted payment and serial
equations are essential here. The integer gate does not supply them. -/
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
  [Scalar.Laws F] {q : Nat} {m : Encoding F q} {s : Independent.Book}
  {b : Independent.Body}

def linked (s : Independent.Book) (p : Pools) :=
  s.tip = p.tip ∧ Independent.CoveredBook s ∧ value s.prior.left ≤ p.prior ∧
    value s.current.left = p.current

theorem credit_step (hq : 2^254 ≤ q) (sync : linked s p)
    (body : Independent.Admit m s b e) (clean : b.batch.burn = 0)
    (height : b.height = n.height) (fees : b.batch.fee = n.fees)
    (ok : good p n e b.batch.moved) :
    let a := build p n b.batch.moved
    linked (Independent.step s b a.created) (finish p a) ∧
      s.live + a.issue = (Independent.step s b a.created).live +
        Independent.expires s b + Independent.haircut s b a.created ∧
      value b.rewards = n.miner + n.prover := by
  intro a
  obtain ⟨money,miner,_⟩ := ok
  have pay : b.prover = n.prover := body.authorized.trans money.2.1.symm
  have same : b.issue = a.issue := by unfold Independent.Body.issue; rw [height,pay]; rfl
  have exactStep := Independent.exact_step hq sync.2.1 body a.created
  rw [same,clean,Nat.add_zero] at exactStep
  have rewards := body.payout
  rw [clean,Nat.add_zero,fees,Independent.Body.issue,height,pay] at rewards
  refine ⟨?_,exactStep,by omega⟩
  obtain ⟨old,now,_⟩ := Independent.charges hq sync.2.1 body
  rw [clean,Nat.add_zero,same,sync.2.2.2] at now
  have balance : value (Independent.newRest s b).left = a.created := by
    rw [now]
    change p.current + b.batch.moved + (subsidy n.height + n.prover) =
      p.current + b.batch.moved + subsidy n.height + n.prover
    omega
  have tick : b.height = a.height := height
  have eq : b.seal ↔ a.seal := by unfold Independent.Body.seal Master.seal; rw [tick]
  have cover := Independent.step_covered hq sync.2.1 body a.created
  refine ⟨?_,cover,?_⟩
  · unfold Independent.step finish
    split <;> split <;> exact tick
  by_cases closing : a.seal
  · simp only [Independent.step,finish,if_pos closing,if_pos (eq.mpr closing)]
    have cut := cut_total Coin.atoms (Independent.newRest s b).left (Nat.le_of_eq balance)
    exact ⟨by simpa only [roll,value,total_map,scaled] using cut,rfl⟩
  · simp only [Independent.step,finish,if_neg closing,if_neg (mt eq.mp closing)]
    have := sync.2.2.1
    exact ⟨show value (Independent.oldRest s b).left ≤ p.prior - b.batch.moved by omega,balance⟩

end ZeroPools

namespace ZeroPools
open Xad

variable {D : Type}

/-- Retaining the scenario set at a validated boundary suffices for
subsequent numerical checks. The extra state D may be large. -/
abbrev Event (D : Type) := Notice × Nat × Expand D

def run (states : Option (Frontier D)) (log : List (Event D)) :=
  log.foldl (fun saved event =>
    saved.bind fun rows => audit rows event.1 event.2.1 event.2.2) states

theorem restart (s : Frontier D) (history suffix : List (Event D))
    (boundary : Frontier D) (checked : run (some s) history = some boundary) :
    run (some s) (history ++ suffix) = run (some boundary) suffix := by
  unfold run at *
  rw [List.foldl_append,checked]

/-- Every checked input in a successful replay is funded even when a
public report will not identify the two balances after the step. -/
theorem no_overdraft {states out : Frontier D} {n : Notice} {e d : Nat}
    {next : Expand D} {p : Pools} {i j : D}
    (ok : audit states n e next = some out)
    (parent : (p,i) ∈ states) (cover : (d,j) ∈ next (p,i)) :
    d ≤ p.prior ∧ n.fees ≤ p.current+d ∧
    p.stock + subsidy n.height + e =
      (finish p (build p n d)).stock + expiry p (build p n d) + n.loss := by
  obtain ⟨⟨money,_,cut⟩,_⟩ := survives ok parent cover
  have eq := stock_identity money
  obtain ⟨_,award,_,_,_,debit,_,_,fees,_⟩ := money
  rw [Master.issue,award,cut] at eq
  rw [Nat.add_assoc]
  simpa only [build,Nat.add_zero] using And.intro debit (And.intro fees eq)

end ZeroPools
