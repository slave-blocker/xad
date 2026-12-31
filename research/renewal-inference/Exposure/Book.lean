import Exposure.Rows

/-! Three public counters and a first-reference flag per prior slot.
The two shadow sums over live coins exist only in the proof. -/
namespace Renewal.Exposure
open Xad
open OrdinalSerial (Frame materialize)

structure Book where
  seen : Flags
  hi : Nat
  base : Nat
  deductions : Nat

def Book.bounds (u : Book) : Range := ⟨u.base-u.deductions,u.hi⟩
def beginAt (b : Range) : Book := ⟨blank,b.hi,b.lo,0⟩

def update (p : Nat) (t : Table) (u : Book) (b : Notice) : Book :=
  let rows := members b.sheets
  let flags := touched rows
  let first := fresh u.seen flags
  ⟨unite u.seen flags,
    u.hi + total (upper p t) rows + total (posted (high p) first) t + b.issuance - b.burn,
    u.base + total (lower p t) rows + b.issuance,
    u.deductions + total (posted (low p) first) t + b.burn⟩

/-- Count a marked occurrence while it is still live. Already-debited
or otherwise unusable occurrences can only make the bounds wider. -/
structure Backs (p : Nat) (u : Book) (current : Nat) (live : List Coin) : Prop where
  upper : current + total (held (credit p) u.seen) live ≤ u.hi
  lower : u.base + total (held (deficit p) u.seen) live ≤ current + u.deductions

variable {F : Type} {q p : Nat} {s : State} {v : Tape} {u : Book}
variable {f : Frame F} {ss : List Sheet} {current : Nat} {live : List Coin}

theorem init {b : Range} (h : b.Has current) : Backs p (beginAt b) current live := by
  constructor <;> simp only [beginAt,blank_value,Nat.add_zero] <;> first | exact h.1 | exact h.2

theorem Backs.interval (h : Backs p u current live) : u.bounds.Has current := by
  obtain ⟨a,b⟩ := h
  simp only [Book.bounds,Range.Has]
  omega

theorem next_bound (tr : Tracks v s) (h : Report q v s f ss)
    (priced : Reads v.prior.table (members ss) (selected f.batch.old))
    (ok : Backs p u s.pools.current s.prior.left) :
    Backs p (update p v.prior.table u (notice f ss)) (materialize s f).master.created
      (remainingOld s (materialize s f)).left := by
  let flags := touched (members ss)
  have pay := h.debits_paid tr
  have up := release (credits p) u.seen flags tr.old pay.old pay.oldOnce
  have down := release (deficits p) u.seen flags tr.old pay.old pay.oldOnce
  have hit := charges priced p (unite u.seen flags) (by
    intro i hi; simp [unite,flags,hi])
  have paid : value (selected f.batch.old) = f.batch.moved := h.balanced.migration
  have burn : (notice f ss).burn = f.batch.burn := h.seen.burn
  have earns : (notice f ss).issuance = f.issue := rfl
  have a := ok.upper
  have b := ok.lower
  rw [paid] at hit
  constructor
  · change s.pools.current + f.batch.moved + f.issue - f.batch.burn +
      total (held (credit p) (unite u.seen flags)) (debit s.prior.left (selected f.batch.old)) ≤
      u.hi + total (upper p v.prior.table) (members ss) +
        total (posted (high p) (fresh u.seen flags)) v.prior.table +
        (notice f ss).issuance - (notice f ss).burn
    rw [burn,earns]
    have := pay.covered
    omega
  · change u.base + total (lower p v.prior.table) (members ss) + (notice f ss).issuance +
      total (held (deficit p) (unite u.seen flags)) (debit s.prior.left (selected f.batch.old)) ≤
      s.pools.current + f.batch.moved + f.issue - f.batch.burn +
        (u.deductions + total (posted (low p) (fresh u.seen flags)) v.prior.table + (notice f ss).burn)
    rw [burn,earns]
    omega

def estimate (p : Nat) (u : Book) (v : Tape) (b : Notice) :=
  (gross v b).meet (update p v.prior.table u b).bounds

theorem exact_estimate (tr : Tracks v s) (h : Report q v s f ss)
    (priced : Reads v.prior.table (members ss) (selected f.batch.old))
    (ok : Backs p u s.pools.current s.prior.left) :
    (estimate p u v (notice f ss)).Has (materialize s f).master.created :=
  (h.gross_exact tr).meet (next_bound tr h priced ok).interval

theorem tighter (p u v b) : (estimate p u v b).Within (gross v b) :=
  Range.meet_left _ _

def post (p : Nat) (u : Book) (v : Tape) (b : Notice) :=
  if b.seal then beginAt (.exact 0) else update p v.prior.table u b

theorem rollover (tr : Tracks v s) (h : Report q v s f ss)
    (priced : Reads v.prior.table (members ss) (selected f.batch.old))
    (ok : Backs p u s.pools.current s.prior.left) :
    let t := advance s (materialize s f)
    Backs p (post p u v (notice f ss)) t.pools.current t.prior.left := by
  by_cases cut : (materialize s f).master.seal
  · have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [post,if_pos yes,advance,finish,if_pos cut]
    exact init (Range.point _)
  · have no : (notice f ss).seal ≠ true := fun h => cut (of_decide_eq_true h)
    simp only [post,if_neg no,advance,finish,if_neg cut]
    exact next_bound tr h priced ok

end Renewal.Exposure
