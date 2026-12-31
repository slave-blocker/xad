import Receipts
import Result

/-! Passive decoding on accepted prefixes. All decoders use only sums
of public events. The reference pools occur on the specification side. -/
namespace Independent
open Xad

def splitStock (stock : Nat) (recent : List Delta) : Nat × Nat :=
  let now := grossOf recent
  (stock - now, now)

def balances (p : Pools) := (p.prior, p.current)

def Tape.read (t : Tape) : Pools :=
  ⟨t.tip, min (grossOf t.closed) retainedLimit - total Delta.moved t.recent,
    grossOf t.recent⟩

/-- Neither subtraction in the retained reading silently underflows. -/
structure Tracks (t : Tape) (p : Pools) : Prop where
  height : t.tip = p.tip
  size : t.recent.length = p.tip % period
  bounded : t.closed.length ≤ period
  closed : funded t.closed (grossOf t.closed)
  recent : funded t.recent p.current
  prior : p.prior + total Delta.moved t.recent = min (grossOf t.closed) retainedLimit

theorem Tracks.read {t p} (h : Tracks t p) : t.read = p := by
  rw [Tape.read, h.height, gross_exact h.recent, ← h.prior, Nat.add_sub_cancel]

theorem Tracks.split {t p} (h : Tracks t p) : splitStock p.stock t.recent = balances p := by
  rw [splitStock, gross_exact h.recent, Pools.stock, Nat.add_sub_cancel]
  rfl

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable {q : Nat} {m : Encoding F q} {s : State} {b : Block} {e : Nat}
variable {xs : List (Block × Nat)} {t : Tape}

/-- Projection of the payments and rewards of the accepted block.
The master carry, created amount and deduction slots are never read. -/
def receipt (basis : Basis) (b : Block) := observe basis (strip b)

def retained (basis : Basis) (xs : List (Block × Nat)) :=
  tape basis (xs.map eraseEntry)

theorem verified_delta (basis : Basis) (ok : Verified m s b e) :
    (receipt basis b).moved = b.master.moved ∧
    (receipt basis b).incoming + b.master.burn =
      b.master.issue + (receipt basis b).outgoing := by
  have reward := ok.payout
  rw [ok.burn, ok.fees] at reward
  rw [ok.moved, ok.burn]
  exact observe_exact (b := strip b) basis reward

theorem closing_sum (basis : Basis) (h : Tracks t s.pools) (ok : Verified m s b e) :
    funded (receipt basis b :: t.recent) b.master.created := by
  obtain ⟨moved, paid⟩ := verified_delta basis ok
  obtain ⟨_, _, _, _, carry, _, _, _, _, equation, _⟩ := ok.publicCheck
  rw [carry, ← moved] at equation
  exact fund_next h.recent paid equation

theorem tracks_step (basis : Basis) (h : Tracks t s.pools) (ok : Verified m s b e) :
    Tracks (recordDelta t b.master.height (receipt basis b)) (advance s b).pools := by
  have full := closing_sum basis h ok
  have moved := (verified_delta basis ok).1
  obtain ⟨height, _, _, _, _, limit, _⟩ := ok.publicCheck
  rw [advance_pools]
  unfold recordDelta finish Master.seal
  split
  · next cut =>
    have small := Nat.mod_lt s.pools.tip (show 0 < period by decide)
    refine ⟨rfl, cut.symm, ?_, ?_, rfl, ?_⟩
    · simp only [List.length_cons, h.size]
      omega
    · rw [gross_exact full]
      exact full
    · simp only [gross_exact full, total_nil, Nat.add_zero]
  · next mid =>
    refine ⟨rfl, ?_, h.bounded, h.closed, full, ?_⟩
    · rw [height] at mid
      simp only [List.length_cons, h.size, height, next_mod mid]
    · simp only [total_cons, moved, ← h.prior]
      omega

/-- Works on every accepted branch, hence also on any subset satisfying
additional transaction counts, checkpoint eligibility or mining rules. -/
theorem tracks_history (basis : Basis) (run : VerifiedRun m xs s) :
    Tracks (retained basis xs) s.pools := by
  induction run with
  | start => exact ⟨rfl, rfl, Nat.zero_le _, rfl, rfl, rfl⟩
  | extend _ ok ih =>
    simp only [retained, List.map_append, List.map_singleton, eraseEntry, tape_snoc]
    exact tracks_step basis ih ok

theorem accepted_history (basis : Basis) (run : VerifiedRun m xs s) :
    splitStock s.pools.stock (retained basis xs).recent = balances s.pools ∧
    (retained basis xs).read = s.pools := by
  have h := tracks_history basis run
  exact ⟨h.split, h.read⟩

/-- Any representation exposing even just stock and the net open sum
separates different balance pairs. No future block or update oracle. -/
theorem distinguish_history {α : Type} (stock netOpen : α → Nat) (basis : Basis)
    {ys u} (left : VerifiedRun m xs s) (right : VerifiedRun m ys u) {a : α}
    (ls : stock a = s.pools.stock) (rs : stock a = u.pools.stock)
    (ln : netOpen a = grossOf (retained basis xs).recent)
    (rn : netOpen a = grossOf (retained basis ys).recent) :
    balances s.pools = balances u.pools := by
  rw [← (accepted_history basis left).1, ← (accepted_history basis right).1,
    splitStock, splitStock, ← ls, ← rs, ← ln, ← rn]

/-- At the seal the last migration is charged before expiry. The closed
events still determine the gross denominator after the reset. -/
theorem seal_report (basis : Basis) (run : VerifiedRun m xs s) (ok : Verified m s b e)
    (cut : b.master.seal) :
    let before := retained basis xs
    let after := retained basis (xs ++ [(b,e)])
    let gross := grossOf after.closed
    after.recent = [] ∧ gross = b.master.created ∧
    s.pools.stock - grossOf before.recent - (receipt basis b).moved = expiry s.pools b.master ∧
    gross - retainedLimit = reduction b.master ∧
    (∀ amount, cutAmount gross amount = cutAmount b.master.created amount) ∧
    balances (advance s b).pools = (min gross retainedLimit, 0) := by
  have h := tracks_history basis run
  have last : retained basis (xs ++ [(b,e)]) =
      ⟨b.master.height, receipt basis b :: (retained basis xs).recent, []⟩ := by
    simp only [retained, List.map_append, List.map_singleton, tape_snoc, eraseEntry,
      recordDelta, strip, if_pos (show b.master.height % period = 0 from cut)]
    rfl
  simp only [last, gross_exact (closing_sum basis h ok), gross_exact h.recent,
    (verified_delta basis ok).1, expiry, reduction, advance_pools, finish, if_pos cut,
    Pools.stock, Nat.add_sub_cancel, balances, and_self, implies_true]

/-- The same result for the format with no carry or created fields.
Join the independent credit calculation and the reference audit. -/
theorem reduced_history [Scalar.Laws F] (hq : 2^254 ≤ q) {bs w book}
    (run : Reduced m bs w book) (basis : Basis) :
    grossOf (tape basis bs).recent = value book.current.left ∧
    splitStock w.read.stock (tape basis bs).recent = balances w.read ∧
    (tape basis bs).read = w.read := by
  obtain ⟨ys, _, path, eq⟩ := credit_trace run
  have credits := gross_exact (open_credits hq path basis)
  unfold labels at credits
  rw [eq] at credits
  obtain ⟨_, _, _, _, verified, erased⟩ := reconstruct hq run
  have pub := accepted_history basis verified
  unfold retained at pub
  rw [erased] at pub
  exact ⟨credits, pub⟩

/-- At fixed stock and open inflows/outflows, the only missing scalar
for the split is total migration, and the split also determines it. -/
theorem migration_iff (basis : Basis) {ys u}
    (left : VerifiedRun m xs s) (right : VerifiedRun m ys u)
    (stock : s.pools.stock = u.pools.stock)
    (incoming : total Delta.incoming (retained basis xs).recent =
      total Delta.incoming (retained basis ys).recent)
    (outgoing : total Delta.outgoing (retained basis xs).recent =
      total Delta.outgoing (retained basis ys).recent) :
    balances s.pools = balances u.pools ↔
      total Delta.moved (retained basis xs).recent =
        total Delta.moved (retained basis ys).recent := by
  have l := (tracks_history basis left).recent
  have r := (tracks_history basis right).recent
  unfold funded at l r
  unfold Pools.stock at stock
  simp only [balances, Prod.mk.injEq]
  omega

/-- Even if all migration fields were suppressed, post-seal stock plus
the exact reduction gives the pre-reduction gross. Together with inflows
and outflows it reveals total migration, not necessarily its timing. -/
def inferMoved (stockAfter loss incoming outgoing : Nat) :=
  stockAfter + loss + outgoing - incoming

theorem seal_without_migration (basis : Basis) (run : VerifiedRun m xs s)
    (ok : Verified m s b e) (cut : b.master.seal) :
    let ds := receipt basis b :: (retained basis xs).recent
    let kept := (advance s b).pools.stock
    kept + reduction b.master = b.master.created ∧
    inferMoved kept (reduction b.master) (total Delta.incoming ds) (total Delta.outgoing ds) =
      total Delta.moved ds ∧
    expiry s.pools b.master + total Delta.moved ds =
      min (grossOf (retained basis xs).closed) retainedLimit := by
  have track := tracks_history basis run
  have full := closing_sum basis track ok
  have sum : (advance s b).pools.stock + reduction b.master = b.master.created := by
    simp only [advance_pools, finish, reduction, if_pos cut, Pools.stock]
    omega
  refine ⟨sum, ?_, ?_⟩
  · unfold inferMoved
    rw [sum, full, Nat.add_sub_cancel_left]
  · have limit := ok.publicCheck.2.2.2.2.2.1
    rw [expiry, if_pos cut, total_cons, (verified_delta basis ok).1, ← track.prior]
    omega

end Independent
