import V15

/-! The integer gate for a fixed candidate master. Ages, checkpoint award,
parent state and the result of reconstructing the spend pool are fixed.
The gate neither verifies transactions nor chooses a block. -/
namespace Renewal.Capacity
open Xad Reservation
open OrdinalSerial (due)

structure Context where
  prior : Nat
  locked : Nat
  mature : Option Nat
  carry : Nat
  height : Nat
  prover : Nat
  active : Bool
  deriving Repr, DecidableEq

/-- Mirror the zero fast path and the three tests of Ledger::renewals_fit.
A failed reconstruction cannot support any positive reservation. -/
def Context.fits (c : Context) (charge : Nat) : Prop :=
  (charge = 0 ∧ c.active = false) ∨
    ((charge = 0 ∨ ∃ m, c.mature = some m ∧ charge ≤ m) ∧
     charge ≤ c.prior - c.locked ∧
     c.carry + charge + subsidy c.height + c.prover ≤ retainedLimit - due c.height)

/-- Executable record of the gate for differential tests. -/
def Context.accept (c : Context) (charge : Nat) : Bool :=
  (charge == 0 && !c.active) ||
    ((charge == 0 || c.mature.any (fun m => decide (charge ≤ m))) &&
    decide (charge ≤ c.prior - c.locked) &&
    decide (c.carry + charge + subsidy c.height + c.prover ≤ retainedLimit - due c.height))

theorem accept_iff (c : Context) (charge : Nat) :
    c.accept charge = true ↔ c.fits charge := by
  cases h : c.mature <;> simp [Context.accept,Context.fits,h,Option.any,and_assoc]

def Context.room (c : Context) : Nat :=
  min (c.mature.getD 0) (min (c.prior - c.locked)
    (retainedLimit - (c.carry + subsidy c.height + c.prover + due c.height)))

variable {c : Context} {charge cost used count : Nat}

theorem zero_gate (c : Context) :
    c.fits 0 ↔ c.active = false ∨
      c.carry + subsidy c.height + c.prover ≤ retainedLimit - due c.height := by
  simp [Context.fits]

theorem positive_gate (positive : 0 < charge) :
    c.fits charge ↔ charge ≤ c.room := by
  unfold Context.fits Context.room
  cases h : c.mature with
  | none => simp [h, Nat.ne_of_gt positive]
  | some m =>
    simp [h, Nat.ne_of_gt positive]
    omega

theorem additional_gate (positive : 0 < cost) :
    c.fits (used + cost) ↔ cost ≤ c.room - used := by
  rw [positive_gate (by omega)]
  omega

theorem packing_order (positive : 0 < charge) (fit : c.fits charge)
    (smaller : 0 < cost) (sub : cost ≤ charge) : c.fits cost := by
  rw [positive_gate smaller]
  exact Nat.le_trans sub ((positive_gate positive).mp fit)

/-- Exact number of identical positive charges that fit on top of a
fixed pending sum. This is a gate on charges, independent of weight. -/
theorem equal_charges (positive : 0 < cost) (nonempty : 0 < count) :
    c.fits (used + count * cost) ↔ count ≤ (c.room - used) / cost := by
  rw [additional_gate (Nat.mul_pos nonempty positive), Nat.le_div_iff_mul_le positive]

def snapshot (v : Book) (b : Notice) (locked : Nat) (mature : Option Nat) : Context :=
  ⟨v.pools.prior,locked,mature,v.pools.current,b.height,b.extra,v.active⟩

variable {start v : Book} {b : Notice} {e locked m p d n : Nat}

/-- For a checked, burn-free master with a positive reservation, the
guard is already proved. The maturity tests are additional conditions. -/
theorem checked_gate (ok : Check v b e) (clean : b.burn = 0)
    (positive : 0 < reserved v b) (mature : Option Nat) :
    (snapshot v b locked mature).fits (reserved v b) ↔
      reserved v b ≤ mature.getD 0 ∧ reserved v b + locked ≤ v.pools.prior := by
  have mark : uncertain v b = true := by simp [uncertain,positive]
  have guard := ok.2.2.2.2 mark
  simp only [header,Notice.issuance,clean,Nat.sub_zero] at guard
  rw [positive_gate positive]
  simp only [snapshot,Context.room]
  omega

/-- Every checked prefix with imports has to fund all those reservations,
all awards already paid, and the remaining scheduled subsidies. This
holds also immediately before the final expiry. -/
theorem period_budget (run : V15.Prefix start v m p d n) (ok : Check v b e)
    (clean : b.burn = 0) (positive : 0 < d + reserved v b) :
    d + reserved v b ≤ start.pools.prior ∧
      d + reserved v b + (m + subsidy b.height + due b.height) +
        (p + b.extra) ≤ retainedLimit := by
  obtain ⟨now,old,marked,_⟩ := V15.totals run
  have mark : uncertain v b = true := by
    simp [uncertain,marked]
    omega
  have guard := ok.2.2.2.2 mark
  have debit : reserved v b ≤ v.pools.prior := ok.2.1.2.2.2.2.2.1
  simp only [header,Notice.issuance,clean,Nat.sub_zero] at guard
  omega

theorem pending_step {h : Nat} (inside : h % period ≠ 0) :
    subsidy (nextHeight h) + due (nextHeight h) = due h := by
  by_cases wrap : h = 7*period
  · subst h; exact (inside (by decide)).elim
  rw [nextHeight,if_neg wrap]
  unfold due subsidy period at *
  repeat' first | omega | split

theorem pending_start {h : Nat} (edge : h % period = 0) :
    subsidy (nextHeight h) + due (nextHeight h) =
      if h < 2 * period then period * 264000 else period * 6000 := by
  by_cases wrap : h = 7*period
  · subst h; decide
  rw [nextHeight,if_neg wrap]
  unfold due subsidy period at *
  repeat' first | omega | split

theorem paid_and_pending (run : V15.Prefix start v m p d n) :
    m + (subsidy (nextHeight v.pools.tip) + due (nextHeight v.pools.tip)) =
      subsidy (nextHeight start.pools.tip) + due (nextHeight start.pools.tip) := by
  induction run with
  | begin => simp
  | @extend book _ _ _ _ notice entitlement _ ok _ inside ih =>
    have step : notice.height = nextHeight book.pools.tip := ok.2.1.1
    have tip : (post book notice).pools.tip = notice.height := by
      simp only [post,finish,if_neg inside]
      rfl
    rw [tip,pending_step (show notice.height % period ≠ 0 from inside),step]
    omega

/-- No assumed constant-rate schedule. The prefix determines the rate
from its opening tip, including the loop back after seven periods. -/
theorem period_schedule (run : V15.Prefix start v m p d n) (ok : Check v b e)
    (edge : start.pools.tip % period = 0) :
    m + subsidy b.height + due b.height =
      if start.pools.tip < 2 * period then period * 264000 else period * 6000 := by
  have height : b.height = nextHeight v.pools.tip := ok.2.1.1
  rw [height,Nat.add_assoc,paid_and_pending run,pending_start edge]

theorem initial_period_budget (run : V15.Prefix start v m p d n) (ok : Check v b e)
    (clean : b.burn = 0) (positive : 0 < d + reserved v b)
    (edge : start.pools.tip % period = 0) (early : start.pools.tip < 2 * period) :
    d + reserved v b + (p + b.extra) ≤ 91136087137 := by
  have h := (period_budget run ok clean positive).2
  rw [period_schedule run ok edge,if_pos early] at h
  have : retainedLimit - period * 264000 = 91136087137 := by decide
  omega

theorem tail_period_budget (run : V15.Prefix start v m p d n) (ok : Check v b e)
    (clean : b.burn = 0) (positive : 0 < d + reserved v b)
    (edge : start.pools.tip % period = 0) (tail : 2 * period ≤ start.pools.tip) :
    d + reserved v b + (p + b.extra) ≤ 180300887137 := by
  have h := (period_budget run ok clean positive).2
  rw [period_schedule run ok edge,if_neg (Nat.not_lt.mpr tail)] at h
  have : retainedLimit - period * 6000 = 180300887137 := by decide
  omega

end Renewal.Capacity
