import Disclosure

/-! A validator for the monetary model that stores events and never
constructs a balance pair. The public data still determines that pair. -/
namespace Independent
open Xad

/-- Migration in the open period cancels in the reserve test. Use the
parent only. The proposed burn cannot make room for its own award. -/
def fits (t : Tape) (award : Nat) :=
  min (grossOf t.closed) retainedLimit + total Delta.incoming t.recent +
    miningReserve t.tip + award ≤ capacity + total Delta.outgoing t.recent

def recordBody (basis : Basis) (t : Tape) (b : Body) :=
  recordDelta t b.height (observe basis b)

/-- Only a seal needs a conversion denominator. -/
def priceBase (basis : Basis) (t : Tape) (b : Body) :=
  if b.seal then grossOf (observe basis b :: t.recent) else 0

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable {q : Nat} {m : Encoding F q} {s : Book} {b : Body} {e : Nat}
variable {xs : List (Body × Nat)} {w : Window} {t : Tape} {basis : Basis}

inductive ByEvents (m : Encoding F q) (basis : Basis) :
    List (Body × Nat) → Tape → Book → Prop
  | start : ByEvents m basis [] blank Independent.start
  | extend {xs t s b e} : ByEvents m basis xs t s → Admit m s b e → Registered b →
      fits t b.prover → ByEvents m basis (xs ++ [(b,e)]) (recordBody basis t b)
        (step s b (priceBase basis t b))

theorem fits_iff {p} (track : Tracks t p) (award : Nat) :
    fits t award ↔ Room p award := by
  have now := track.recent
  unfold funded at now
  rw [fits, track.height, ← track.prior, Room, Pools.stock]
  omega

variable [Scalar.Laws F]

theorem reduced_tracks (hq : 2^254 ≤ q) (run : Reduced m xs w s) (basis : Basis) :
    Tracks (tape basis xs) w.read := by
  obtain ⟨_, _, _, _, verified, erased⟩ := reconstruct hq run
  have h := tracks_history basis verified
  unfold retained at h
  rw [erased] at h
  exact h

theorem same_step (hq : 2^254 ≤ q) (run : Reduced m xs w s)
    (ok : Admit m s b e) (reg : Registered b) (room : Room w.read b.prover)
    (basis : Basis) :
    step s b (priceBase basis (tape basis xs) b) = step s b (scale w b) := by
  by_cases cut : b.seal
  · obtain ⟨sync, sound, _⟩ := reconstruct hq run
    have verified := derive hq sync sound ok reg room
    have full := closing_sum basis (reduced_tracks hq run basis) verified
    have eq : grossOf (observe basis b :: (tape basis xs).recent) = scale w b :=
      gross_exact full
    rw [priceBase, if_pos cut, eq]
  · simp only [step, if_neg cut]

theorem to_events (hq : 2^254 ≤ q) (run : Reduced m xs w s) (basis : Basis) :
    ByEvents m basis xs (tape basis xs) s := by
  induction run with
  | nil => exact .start
  | @snoc xs w s b e prev ok reg room ih =>
    rw [tape_snoc, ← same_step hq prev ok reg room basis]
    exact .extend ih ok reg ((fits_iff (reduced_tracks hq prev basis) _).mpr room)

theorem from_events (hq : 2^254 ≤ q) (run : ByEvents m basis xs t s) :
    t = tape basis xs ∧ ∃ w, Reduced m xs w s := by
  induction run with
  | start => exact ⟨rfl, _, .nil⟩
  | @extend xs t s b e _ ok reg gate ih =>
    obtain ⟨rfl, w, prev⟩ := ih
    have room := (fits_iff (reduced_tracks hq prev basis) _).mp gate
    rw [tape_snoc, same_step hq prev ok reg room basis]
    exact ⟨rfl, _, .snoc prev ok reg room⟩

/-- Equality of accepted histories with the original monetary model,
after projection. No modified award ceiling or reduction fraction. -/
theorem events_iff (m : Encoding F q) (hq : 2^254 ≤ q) (basis : Basis)
    (xs : List (Body × Nat)) (reg : ∀ x ∈ xs, Registered x.1) :
    (∃ t s, ByEvents m basis xs t s) ↔
      ∃ ys u, VerifiedRun m ys u ∧ ys.map eraseEntry = xs := by
  rw [← format_iff m hq xs reg]
  constructor
  · rintro ⟨t, s, h⟩
    obtain ⟨w, prev⟩ := (from_events hq h).2
    exact ⟨w, s, prev⟩
  · rintro ⟨w, s, h⟩
    exact ⟨_, _, to_events hq h basis⟩

def checkNext (parent : Option Pools) (x : Flow × Nat) :=
  parent.bind fun p => propose p (expand p x.1) x.2

theorem suffix_read (parent : Option Window) (suffix : List (Flow × Nat)) :
    suffix.foldl checkNext (parent.map Window.read) =
      (suffix.foldl auditEntry parent).map Window.read := by
  induction suffix generalizing parent with
  | nil => rfl
  | cons x xs ih =>
    rw [List.foldl_cons, List.foldl_cons, ← ih]
    cases parent with
    | none => rfl
    | some w =>
      exact congrArg (fun init => xs.foldl checkNext init) (public_step w x.1 x.2).symm

/-- After pruning, use only the retained events for the initial reading.
Include malformed proposed flows and rejection in the comparison. -/
theorem pruned_audit (hq : 2^254 ≤ q) (run : ByEvents m basis xs t s)
    (suffix : List (Flow × Nat)) :
    suffix.foldl checkNext (some t.read) =
      ((events xs ++ suffix).foldl auditEntry (some empty)).map Window.read := by
  obtain ⟨rfl, w, prev⟩ := from_events hq run
  rw [List.foldl_append, (public_trace hq prev).1, (reduced_tracks hq prev basis).read]
  exact suffix_read (some w) suffix

/-- For the validator using only events, separate credit conservation,
the public cap and the reconstruction of both balances. -/
theorem event_guarantees (hq : 2^254 ≤ q) (run : ByEvents m basis xs t s) :
    (∃ ys losses, Path m start ys s losses ∧ labels ys = xs ∧
      total issued xs = s.live + losses) ∧
    s.live ≤ t.read.stock ∧ t.read.stock + miningReserve t.tip ≤ capacity ∧
    grossOf t.recent = value s.current.left ∧
    splitStock t.read.stock t.recent = balances t.read := by
  obtain ⟨rfl, w, prev⟩ := from_events hq run
  obtain ⟨_, backed, cap, ys, losses, _, _, path, eq, _, _, credits, _⟩ := supply hq prev
  obtain ⟨now, split, read⟩ := reduced_history hq prev basis
  have height := (reduced_tracks hq prev basis).height
  rw [read, height]
  exact ⟨⟨ys, losses, path, eq, credits⟩, backed, cap, now, split⟩

end Independent
