import Exposure.Book

/-! Keep the earlier decision and installed tape whenever the original
interval permits a decision. At a refusal, try the smaller interval
with the same pricing rule. No new fields in the notice. -/
namespace Renewal.Exposure
open Xad

def permitted (policy : Policy) (v : Tape) (b : Notice) (g : Range) :=
  Allowed policy g (newAfter v b).table b.seal (OrdinalSerial.due b.height)
instance (policy v b g) : Decidable (permitted policy v b g) := by
  unfold permitted
  infer_instance

def choose (policy : Policy) (p : Nat) (u : Book) (v : Tape) (b : Notice) :=
  if permitted policy v b (gross v b) then gross v b else estimate p u v b

/-- Only the gross interval is a parameter. Specializing to the
earlier interval gives the original numerical update by definition. -/
def commitAt (v : Tape) (b : Notice) (g : Range) : Tape :=
  let current := newAfter v b
  if b.seal then
    ⟨b.height,g.clip retainedLimit,.exact 0,current.reduce g.hi,vacant,dustBound g.hi current.left⟩
  else
    ⟨b.height,stockBeforeCut v b,g,oldAfter v b,current,v.dust⟩

def Gate (policy : Policy) (v : Tape) (b : Notice) (e : Nat) (g : Range) :=
  b.height = nextHeight v.tip ∧
  b.extra = e ∧ (b.extra = 0 ∨ 20 ≤ b.extra ∧ b.extra ≤ maxProver) ∧
  v.stock.hi + miningReserve v.tip + b.extra ≤ capacity ∧
  total Award.atoms b.miner + b.burn = subsidy b.height + b.fees ∧
  total Award.atoms b.prover = b.extra ∧
  total Sheet.old b.sheets ≤ v.prior.left ∧
  total Sheet.now b.sheets ≤ v.now.left ∧
  g.lo ≤ g.hi ∧ permitted policy v b g ∧
  (commitAt v b g).stock.hi + miningReserve b.height ≤ capacity

instance (policy v b e g) : Decidable (Gate policy v b e g) := by
  unfold Gate
  infer_instance

structure Scan where
  tape : Tape
  book : Book

def resume (v : Tape) : Scan := ⟨v,beginAt v.current⟩

def selectedRange (policy : Policy) (p : Nat) (z : Scan) (b : Notice) :=
  choose policy p z.book z.tape b

def Approved (policy : Policy) (p : Nat) (z : Scan) (b : Notice) (e : Nat) :=
  Gate policy z.tape b e (selectedRange policy p z b)

instance (policy p z b e) : Decidable (Approved policy p z b e) := by
  unfold Approved
  infer_instance

def next (policy : Policy) (p : Nat) (z : Scan) (b : Notice) : Scan :=
  ⟨commitAt z.tape b (selectedRange policy p z b), post p z.book z.tape b⟩

def check (policy : Policy) (p : Nat) (z : Scan) (b : Notice) (e : Nat) :=
  if Approved policy p z b e then some (next policy p z b) else none

def replay (policy : Policy) (p : Nat) (z : Scan) : Families.Log → Option Scan
  | [] => some z
  | (b,e)::rest => (check policy p z b e).bind (fun w => replay policy p w rest)

variable {policy : Policy} {p e : Nat} {b : Notice} {v : Tape} {z : Scan}

theorem old_gate : Gate policy v b e (gross v b) ↔ Audit policy v b e := Iff.rfl

theorem keep (pass : Audit policy z.tape b e) :
    Approved policy p z b e ∧ (next policy p z b).tape = install z.tape b := by
  have yes : permitted policy z.tape b (gross z.tape b) := pass.2.2.2.2.2.2.2.2.2.1
  simp only [Approved,next,selectedRange,choose,if_pos yes]
  exact ⟨pass,rfl⟩

theorem unchanged {log : Families.Log} {w : Tape}
    (pass : Renewal.replay policy z.tape log = some w) (p : Nat) :
    ∃ r, replay policy p z log = some r ∧ r.tape = w := by
  induction log generalizing z with
  | nil => exact ⟨z,rfl,Option.some.inj pass⟩
  | cons pair xs ih =>
    obtain ⟨b,e⟩ := pair
    rw [Renewal.replay] at pass
    by_cases ok : Audit policy z.tape b e
    · obtain ⟨approve,same⟩ := keep (p := p) ok
      rw [Renewal.check,if_pos ok,Option.some_bind,← same] at pass
      rw [replay,check,if_pos approve,Option.some_bind]
      exact ih pass
    · rw [Renewal.check,if_neg ok] at pass
      contradiction

theorem pruned {log : Families.Log} {w : Scan}
    (pass : replay policy p z log = some w) (suffix : Families.Log) :
    replay policy p z (log ++ suffix) = replay policy p w suffix := by
  induction log generalizing z with
  | nil => rw [← Option.some.inj pass]; rfl
  | cons pair xs ih =>
    obtain ⟨b,e⟩ := pair
    rw [replay] at pass
    rw [List.cons_append,replay]
    cases h : check policy p z b e with
    | none => rw [h] at pass; contradiction
    | some t =>
      rw [h] at pass
      exact ih pass

theorem within (policy p z b) :
    (selectedRange policy p z b).Within (gross z.tape b) := by
  unfold selectedRange choose
  split
  · exact ⟨Nat.le_refl _,Nat.le_refl _⟩
  · exact tighter _ _ _ _

theorem tip (v b g) : (commitAt v b g).tip = b.height := by
  unfold commitAt; dsimp only; split <;> rfl

theorem post_reserve {g : Range} (height : b.height = nextHeight v.tip)
    (room : v.stock.hi + miningReserve v.tip + b.extra ≤ capacity)
    (bound : g.Within (gross v b)) :
    (commitAt v b g).stock.hi + miningReserve b.height ≤ capacity := by
  have prior := post_room (b := b) height room
  have upper := bound.2
  unfold commitAt install at *
  dsimp only at *
  split
  · next h => rw [if_pos h] at prior; simp only [Range.clip] at prior ⊢; omega
  · next h => rw [if_neg h] at prior; exact prior

end Renewal.Exposure
