import Prices

/-! The numerical validator. It takes public data only. Authorizations,
authenticated records, exact payment equations, entitlement and spent
markers are checked separately. No commitment or opening enters this file's
executable update. -/
namespace Renewal
open Xad

structure Award where
  slot : Nat
  atoms : Nat
  deriving Repr, DecidableEq

def Award.record (a : Award) : Record := ⟨a.slot,.exact a.atoms⟩

structure Notice where
  height : Nat
  sheets : List Sheet
  miner : List Award
  prover : List Award
  extra : Nat
  deriving Repr, DecidableEq

def Notice.issuance (b : Notice) := subsidy b.height + b.extra
def Notice.fees (b : Notice) := total Sheet.fee b.sheets
def Notice.burn (b : Notice) := total Sheet.burn b.sheets
def Notice.seal (b : Notice) := decide (b.height % period = 0)

structure Catalog where
  table : Table
  left : Nat
  deriving Repr, DecidableEq

def vacant : Catalog := ⟨[],0⟩
def Catalog.reduce (t : Catalog) (g : Nat) : Catalog := ⟨t.table.map (price g),t.left⟩

structure Tape where
  tip : Nat
  stock : Range
  current : Range
  prior : Catalog
  now : Catalog
  dust : Range
  deriving Repr, DecidableEq

def start : Tape := ⟨0,.exact 0,.exact 0,vacant,vacant,.exact 0⟩

def issueRecords (v : Tape) (b : Notice) :=
  additions v.prior.table v.now.table b.sheets ++ (b.miner ++ b.prover).map Award.record

def oldAfter (v : Tape) (b : Notice) : Catalog :=
  ⟨v.prior.table,v.prior.left - total Sheet.old b.sheets⟩

def newAfter (v : Tape) (b : Notice) : Catalog :=
  let add := issueRecords v b
  ⟨v.now.table ++ add,v.now.left - total Sheet.now b.sheets + add.length⟩

def stockBeforeCut (v : Tape) (b : Notice) := v.stock.flow b.issuance b.burn

def remaining (v : Tape) (b : Notice) :=
  let old := oldAfter v b
  (population old.table old.left).add v.dust

def byRows (v : Tape) (b : Notice) :=
  (v.current.add (incoming v.prior.table b.sheets)).flow b.issuance b.burn

def gross (v : Tape) (b : Notice) :=
  (byRows v b).meet ((stockBeforeCut v b).sub (remaining v b))

def expiryEstimate (v : Tape) (b : Notice) :=
  if b.seal then (remaining v b).meet ((stockBeforeCut v b).sub (gross v b)) else .exact 0

def reductionEstimate (v : Tape) (b : Notice) :=
  if b.seal then (gross v b).sub (.exact retainedLimit) else .exact 0

def install (v : Tape) (b : Notice) : Tape :=
  let current := newAfter v b
  let g := gross v b
  if b.seal then
    ⟨b.height,g.clip retainedLimit,.exact 0,current.reduce g.hi,vacant,dustBound g.hi current.left⟩
  else
    ⟨b.height,stockBeforeCut v b,g,oldAfter v b,current,v.dust⟩

theorem installed_tip (v : Tape) (b : Notice) : (install v b).tip = b.height := by
  unfold install; dsimp only; split <;> rfl

/-- Only monetary arithmetic. The caller authenticates the eligible
award e. Current burns cannot fund an award at this step. -/
def Audit (p : Policy) (v : Tape) (b : Notice) (e : Nat) :=
  b.height = nextHeight v.tip ∧
  b.extra = e ∧ (b.extra = 0 ∨ 20 ≤ b.extra ∧ b.extra ≤ maxProver) ∧
  v.stock.hi + miningReserve v.tip + b.extra ≤ capacity ∧
  total Award.atoms b.miner + b.burn = subsidy b.height + b.fees ∧
  total Award.atoms b.prover = b.extra ∧
  total Sheet.old b.sheets ≤ v.prior.left ∧
  total Sheet.now b.sheets ≤ v.now.left ∧
  (gross v b).lo ≤ (gross v b).hi ∧
  Allowed p (gross v b) (newAfter v b).table b.seal (OrdinalSerial.due b.height) ∧
  (install v b).stock.hi + miningReserve b.height ≤ capacity

instance (p : Policy) (v : Tape) (b : Notice) (e : Nat) : Decidable (Audit p v b e) := by
  unfold Audit
  infer_instance

def check (p : Policy) (v : Tape) (b : Notice) (e : Nat) :=
  if Audit p v b e then some (install v b) else none

theorem check_ok {p v b e w} :
    check p v b e = some w ↔ Audit p v b e ∧ install v b = w := by
  unfold check; split <;> simp_all

def replay (p : Policy) (v : Tape) : List (Notice × Nat) → Option Tape
  | [] => some v
  | (b,e)::rest => (check p v b e).bind (fun w => replay p w rest)

theorem replay_append (p : Policy) (v : Tape) (xs ys : List (Notice × Nat)) :
    replay p v (xs ++ ys) = (replay p v xs).bind (fun w => replay p w ys) := by
  induction xs generalizing v with
  | nil => rfl
  | cons pair xs ih =>
    obtain ⟨b,e⟩ := pair
    simp only [List.cons_append,replay]
    cases check p v b e with
    | none => rfl
    | some w => exact ih w

/-- Prune a validated public prefix. This is a continuation result,
not an authentication theorem for a snapshot of unknown provenance. -/
theorem pruned {p v xs w} (verified : replay p v xs = some w) (ys) :
    replay p v (xs ++ ys) = replay p w ys := by
  rw [replay_append,verified]; rfl

end Renewal
