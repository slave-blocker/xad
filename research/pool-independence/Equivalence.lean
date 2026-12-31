import Public

/-! Relate the balance-free block format to the reference monetary model.
The forward implication derives the public checks from payment evidence,
registration fees and the single remaining dynamic issuance policy. -/
namespace Independent
open Xad

def Registered (b : Body) := ∀ p ∈ b.payments, p.burn ≤ p.fee

def attach (w : Window) (s : Book) : State :=
  ⟨w.read, s.prior, s.current, s.older, s.recent⟩

def restore (w : Window) (b : Body) : Block :=
  ⟨expand w.read b.flow, b.payments, b.rewards⟩

def strip (a : Block) : Body :=
  ⟨a.master.height, a.master.prover, a.payments, a.rewards⟩

def eraseEntry (x : Block × Nat) := (strip x.1, x.2)
def scale (w : Window) (b : Body) := b.flow.credit w.read.current

theorem restore_step (w : Window) (s : Book) (b : Body) :
    attach (push w b.flow) (step s b (scale w b)) =
      advance (attach w s) (restore w b) := by
  have cut : (restore w b).master.seal = b.seal := rfl
  unfold attach
  rw [read_push]
  unfold step advance
  by_cases h : b.seal
  · rw [if_pos h, if_pos (show (restore w b).master.seal from cut.symm ▸ h)]
    rfl
  · rw [if_neg h, if_neg (show ¬(restore w b).master.seal by rw [cut]; exact h)]
    rfl

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable {q : Nat} {m : Encoding F q} {s : Book} {w : Window} {b : Body} {e : Nat}

/-- Each step stores only two periods of flows. The input body has no
carry, created field, independent migration total or claimed cut scale. -/
inductive Reduced (m : Encoding F q) : List (Body × Nat) → Window → Book → Prop
  | nil : Reduced m [] empty start
  | snoc {xs w s b e} : Reduced m xs w s → Admit m s b e → Registered b →
      Room w.read b.prover →
      Reduced m (xs ++ [(b,e)]) (push w b.flow) (step s b (scale w b))

variable [Scalar.Laws F]

theorem burn_bound (hq : 2^254 ≤ q) (h : Admit m s b e) (reg : Registered b) :
    b.batch.burn ≤ b.batch.fee ∧ b.batch.burn ≤ b.batch.inNow := by
  have localRule : ∀ p ∈ b.payments, p.burn ≤ p.fee ∧ p.burn ≤ p.inNow := by
    intro p hp
    have proof := h.checks p hp
    have paid := (local_balance hq (evidence_local hq proof)).payment
    have kind : p.burn = 0 ∨ p.inOld = 0 := by
      cases proof
      · exact .inr rfl
      · exact .inr rfl
      · exact .inl rfl
      · exact .inl rfl
    have fee := reg p hp
    omega
  unfold Body.batch
  generalize b.payments = ps at localRule ⊢
  induction ps with
  | nil => exact ⟨Nat.le_refl _, Nat.le_refl _⟩
  | cons p ps ih =>
    obtain ⟨fee, now⟩ := localRule p (by simp)
    obtain ⟨restFee, restNow⟩ := ih (fun x hx => localRule x (by simp [hx]))
    simp only [collect, join, Payment.inNow, selected, List.map_append,
      value, total_append] at now restNow ⊢
    omega

/-- Soundness of the parent is an induction invariant, never a gate in Reduced. -/
theorem derive (hq : 2^254 ≤ q) (sync : s.tip = w.tip) (hs : Sound (attach w s))
    (h : Admit m s b e) (reg : Registered b) (room : Room w.read b.prover) :
    Verified m (attach w s) (restore w b) e := by
  have cover : CoveredBook s := ⟨hs.priorCover, hs.currentCover⟩
  obtain ⟨old, _, now, fees⟩ := charges hq cover h
  obtain ⟨fee, burn⟩ := burn_bound hq h reg
  have prior : value s.prior.left ≤ w.read.prior := hs.priorBound
  have current : value s.current.left ≤ w.read.current := hs.currentBound
  have check : Audit w.read b.flow e := by
    refine ⟨h.height.trans (congrArg nextHeight sync), h.authorized, h.size, room,
      ?_, ?_, fee, ?_⟩ <;> simp only [Body.flow] <;> omega
  exact ⟨audited check, h.checks, h.distinct, h.fresh, rfl, rfl, rfl, h.payout⟩

theorem reconstruct (hq : 2^254 ≤ q) {xs} (run : Reduced m xs w s) :
    s.tip = w.tip ∧ Sound (attach w s) ∧ value s.current.left = w.read.current ∧
    ∃ ys, VerifiedRun m ys (attach w s) ∧ ys.map eraseEntry = xs := by
  induction run with
  | nil => exact ⟨rfl, initial_sound, rfl, [], .start, rfl⟩
  | @snoc xs w s b e _ h reg room ih =>
    obtain ⟨sync, sound, exactNow, ys, prev, eq⟩ := ih
    have ok := derive hq sync sound h reg room
    have after := step_sound hq sound (verified_accepted hq ok)
    rw [← restore_step] at after
    refine ⟨?_, after, ?_, ys ++ [(restore w b, e)], ?_, ?_⟩
    · simp only [step, push, Body.seal, Body.flow]
      split <;> rfl
    · have cover : CoveredBook s := ⟨sound.priorCover, sound.currentCover⟩
      have credit := (charges hq cover h).2.1
      rw [read_push]
      by_cases endNow : b.seal
      · rw [step, if_pos endNow, finish, if_pos (show (expand w.read b.flow).seal from endNow)]
        rfl
      · rw [step, if_neg endNow, finish, if_neg (show ¬(expand w.read b.flow).seal from endNow)]
        simp only [expand, Flow.credit, Body.flow, ← exactNow, Body.issue] at credit ⊢
        omega
    · rw [restore_step]
      exact .extend prev ok
    · rw [List.map_append, eq]
      rfl

omit [Scalar.Laws F] in
theorem erase_step {a : Block} (sync : s.tip = w.tip) (ok : Verified m (attach w s) a e) :
    Admit m s (strip a) e ∧ Room w.read (strip a).prover ∧ restore w (strip a) = a := by
  obtain ⟨audit, same⟩ := (audit_iff _ _ _).mp ok.publicCheck
  obtain ⟨height, auth, size, room, _⟩ := audit
  have payout := ok.payout
  rw [ok.fees, ok.burn] at payout
  refine ⟨⟨height.trans (congrArg nextHeight sync.symm), auth, size,
    ok.checks, ok.distinct, ok.fresh, payout⟩, room, ?_⟩
  have flow : (strip a).flow = project a.master := by
    simp only [project, ok.moved, ok.fees, ok.burn]
    rfl
  unfold restore
  rw [flow]
  change Block.mk (expand (attach w s).pools (project a.master)) a.payments a.rewards = a
  rw [same]

omit [Scalar.Laws F] in
theorem erase_run {ys t} (run : VerifiedRun m ys t)
    (reg : ∀ x ∈ ys.map eraseEntry, Registered x.1) :
    ∃ w s, Reduced m (ys.map eraseEntry) w s ∧ s.tip = w.tip ∧ attach w s = t := by
  induction run with
  | start => exact ⟨empty, start, .nil, rfl, rfl⟩
  | @extend ys t a e _ ok ih =>
    rw [List.map_append, List.map_singleton] at reg ⊢
    obtain ⟨w, s, prev, sync, rfl⟩ := ih (fun x hx => reg x (List.mem_append.mpr (.inl hx)))
    obtain ⟨basic, room, same⟩ := erase_step sync ok
    have r : Registered (strip a) := reg _ (List.mem_append.mpr (.inr (List.mem_singleton_self _)))
    refine ⟨_, _, .snoc prev basic r room, ?_, ?_⟩
    · simp only [step, push, Body.seal, Body.flow]
      split <;> rfl
    · rw [restore_step, same]

theorem format_iff (m : Encoding F q) (hq : 2^254 ≤ q) (xs : List (Body × Nat))
    (reg : ∀ x ∈ xs, Registered x.1) :
    (∃ w s, Reduced m xs w s) ↔
      ∃ ys t, VerifiedRun m ys t ∧ ys.map eraseEntry = xs := by
  constructor
  · rintro ⟨w, s, run⟩
    obtain ⟨_, _, _, ys, ok, eq⟩ := reconstruct hq run
    exact ⟨ys, _, ok, eq⟩
  · rintro ⟨ys, t, ok, rfl⟩
    obtain ⟨w, s, run, _⟩ := erase_run ok reg
    exact ⟨w, s, run⟩

end Independent
