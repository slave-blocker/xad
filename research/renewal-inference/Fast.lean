import Index
import Progress

/-! Indexed public replay. Only current-period records have an ordered
list, kept in reverse to allow cheap additions. At rollover the old
index, aggregate tallies and list disappear. -/
namespace Renewal.Fast
open Xad

structure Archive where
  rows : Index
  left : Nat
  totals : Totals

structure Current where
  rows : Index
  left : Nat
  rev : Table

structure State where
  tip : Nat
  stock : Range
  current : Range
  prior : Archive
  now : Current
  dust : Range

def archive (c : Catalog) : Archive := ⟨index c.table,c.left,summary c.table⟩
def current (c : Catalog) : Current := ⟨index c.table,c.left,c.table.reverse⟩
def compact (v : Tape) : State :=
  ⟨v.tip,v.stock,v.current,archive v.prior,current v.now,v.dust⟩

def issue (u : State) (b : Notice) :=
  additions u.prior.rows u.now.rows b.sheets ++ (b.miner ++ b.prover).map Award.record

def left (u : State) (b : Notice) := u.prior.left - total Sheet.old b.sheets

def preview (u : State) (b : Notice) := (issue u b).reverse ++ u.now.rev

def after (u : State) (b : Notice) : Current :=
  let add := issue u b
  ⟨add.foldl put u.now.rows,u.now.left - total Sheet.now b.sheets + add.length,
    add.reverse ++ u.now.rev⟩

def stock (u : State) (b : Notice) := u.stock.flow b.issuance b.burn

def gross (u : State) (b : Notice) :=
  let prev := (rest u.prior.totals (left u b)).add u.dust
  let forward := (u.current.add (incoming u.prior.rows b.sheets)).flow b.issuance b.burn
  forward.meet ((stock u b).sub prev)

/-- Only a seal traverses the list. The one full price test in
receipt mode is independent of the order of the records. -/
def roll (t : Current) (g : Nat) : Archive :=
  archive ⟨t.rev.reverse.map (price g),t.left⟩

def install (u : State) (b : Notice) : State :=
  let now := after u b
  let g := gross u b
  if b.seal then
    ⟨b.height,g.clip retainedLimit,.exact 0,roll now g.hi,current vacant,dustBound g.hi now.left⟩
  else
    ⟨b.height,stock u b,g,{u.prior with left := left u b},now,u.dust⟩

/-- The final reserve comparison of the specification follows from the
height and pre-award checks (post_room). Omit the redundant computation. -/
def Gate (p : Policy) (u : State) (b : Notice) (e : Nat) :=
  b.height = nextHeight u.tip ∧
  b.extra = e ∧ (b.extra = 0 ∨ 20 ≤ b.extra ∧ b.extra ≤ maxProver) ∧
  u.stock.hi + miningReserve u.tip + b.extra ≤ capacity ∧
  total Award.atoms b.miner + b.burn = subsidy b.height + b.fees ∧
  total Award.atoms b.prover = b.extra ∧
  total Sheet.old b.sheets ≤ u.prior.left ∧
  total Sheet.now b.sheets ≤ u.now.left ∧
  (gross u b).lo ≤ (gross u b).hi ∧
  Allowed p (gross u b) (preview u b) b.seal (OrdinalSerial.due b.height)

instance (p u b e) : Decidable (Gate p u b e) := by unfold Gate; infer_instance

def check (p : Policy) (u : State) (b : Notice) (e : Nat) :=
  if Gate p u b e then some (install u b) else none

def replay (p : Policy) (u : State) : List (Notice × Nat) → Option State
  | [] => some u
  | (b,e)::xs => (check p u b e).bind (fun w => replay p w xs)

theorem issue_eq (v : Tape) (b : Notice) :
    issue (compact v) b = issueRecords v b := by
  simp only [issue,issueRecords,compact,archive,current,additions_index]

theorem after_eq (v : Tape) (b : Notice) :
    after (compact v) b = current (newAfter v b) := by
  rw [after,issue_eq]
  simp only [compact,current,newAfter,extend,List.reverse_append]

theorem gross_eq (v : Tape) (b : Notice) :
    gross (compact v) b = Renewal.gross v b := by
  simp only [gross,stock,left,compact,archive,current,residual_lookup,incoming_index]
  rfl

theorem install_eq (v : Tape) (b : Notice) :
    install (compact v) b = compact (Renewal.install v b) := by
  rw [install,after_eq,gross_eq,Renewal.install]
  dsimp only
  split
  · simp only [compact,roll,current,List.reverse_reverse,Catalog.reduce]
  · rfl

theorem allowed_reverse (p g t cut due) :
    Allowed p g (List.reverse t) cut due ↔ Allowed p g t cut due := by
  simp only [Allowed,stable,List.all_eq_true,List.mem_reverse]

theorem gate_iff (p v b e) : Gate p (compact v) b e ↔ Audit p v b e := by
  have same : preview (compact v) b = (after (compact v) b).rev := rfl
  rw [Gate,gross_eq,same,after_eq]
  simp only [current,allowed_reverse]
  constructor
  · rintro ⟨order,earn,award,room,miner,prover,prior,now,ord,rule⟩
    exact ⟨order,earn,award,room,miner,prover,prior,now,ord,rule,post_room order room⟩
  · rintro ⟨order,earn,award,room,miner,prover,prior,now,ord,rule,_⟩
    exact ⟨order,earn,award,room,miner,prover,prior,now,ord,rule⟩

theorem check_eq (p v b e) :
    check p (compact v) b e = (Renewal.check p v b e).map compact := by
  unfold check Renewal.check
  by_cases ok : Audit p v b e
  · rw [if_pos ok,if_pos ((gate_iff p v b e).mpr ok),install_eq]; rfl
  · rw [if_neg ok,if_neg (fun h => ok ((gate_iff p v b e).mp h))]; rfl

theorem replay_eq (p v xs) :
    replay p (compact v) xs = (Renewal.replay p v xs).map compact := by
  induction xs generalizing v with
  | nil => rfl
  | cons pair xs ih =>
    obtain ⟨b,e⟩ := pair
    rw [replay,Renewal.replay,check_eq]
    cases Renewal.check p v b e with
    | none => rfl
    | some w => exact ih w

theorem resume {p v xs w} (verified : Renewal.replay p v xs = some w) (suffix) :
    replay p (compact w) suffix = (Renewal.replay p v (xs ++ suffix)).map compact := by
  rw [pruned verified,replay_eq]

end Renewal.Fast
