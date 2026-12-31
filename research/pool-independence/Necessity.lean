import Public

/-! Any exact streaming auditor of the reference public machine contains
enough information to recover both balances. No specific representation
or requirement to expose balances is built into its interface. -/
namespace Independent
open Xad

structure Auditor (α : Type) where
  represents : Pools → α → Prop
  stock : α → Nat
  update : α → Flow → Nat → α × Nat
  accurate : ∀ {p a}, represents p a → stock a = p.stock
  correct : ∀ {p a f e}, represents p a → Audit p f e →
    represents (finish p (expand p f)) (update a f e).1 ∧
    (update a f e).2 = expiry p (expand p f)

variable {α : Type} (audit : Auditor α)

/-- Simulate zero migrations, burns and additional awards until the
next seal. Each hypothetical flow uses just the public calendar. -/
def forecast : Nat → Nat → α → Nat
  | 0, _, _ => 0
  | fuel + 1, tip, a =>
    let h := nextHeight tip
    let response := audit.update a ⟨h, 0, 0, 0, 0⟩ 0
    if h % period = 0 then response.2 else forecast fuel h response.1

theorem forecast_exact {p : Pools} {a : α} (valid : p.valid)
    (rep : audit.represents p a) (fuel : Nat) (enough : period ≤ fuel + p.tip % period) :
    forecast audit fuel p.tip a = p.prior := by
  induction fuel generalizing p a with
  | zero =>
    have := Nat.mod_lt p.tip (show 0 < period by decide)
    omega
  | succ fuel ih =>
    have ok := idle_valid valid
    obtain ⟨allowed, expanded⟩ := (audit_iff _ _ _).mp ok
    obtain ⟨next, expired⟩ := audit.correct rep allowed
    rw [expanded] at next expired
    let response := audit.update a (project (idleMaster p)) 0
    rw [forecast]
    change (if nextHeight p.tip % period = 0 then response.2
      else forecast audit fuel (nextHeight p.tip) response.1) = _
    split
    · next endPeriod =>
      have cut : (idleMaster p).seal := endPeriod
      exact expired.trans (by rw [expiry, if_pos cut]; rfl)
    · next mid =>
      have noCut : ¬(idleMaster p).seal := mid
      have tip : (finish p (idleMaster p)).tip = nextHeight p.tip := by
        rw [finish, if_neg noCut]
        rfl
      have more := ih (finish_valid valid ok) next (by rw [tip, next_mod mid]; omega)
      rw [tip] at more
      exact more.trans (by rw [finish, if_neg noCut]; rfl)

def decode (tip : Nat) (a : α) : Pools :=
  let prior := forecast audit period tip a
  ⟨tip, prior, audit.stock a - prior⟩

theorem recover_balances {p : Pools} {a : α} (valid : p.valid)
    (rep : audit.represents p a) : decode audit p.tip a = p := by
  simp only [decode, forecast_exact audit valid rep period (by omega),
    audit.accurate rep, Pools.stock, Nat.add_sub_cancel_left]

theorem distinguish {p q : Pools} {a : α} (vp : p.valid) (vq : q.valid)
    (hp : audit.represents p a) (hq : audit.represents q a) (tip : p.tip = q.tip) :
    p = q := by
  have eq := recover_balances audit vp hp
  rw [tip] at eq
  exact eq.symm.trans (recover_balances audit vq hq)

/-- The retained event log itself is one such representation. -/
def logAuditor : Auditor Window where
  represents p w := w.read = p
  stock w := w.read.stock
  update w f _ := (push w f, expiry w.read (expand w.read f))
  accurate := by intro p w h; exact congrArg Pools.stock h
  correct := by
    intro p w f e h _
    rw [← h]
    exact ⟨read_push w f, rfl⟩

end Independent
