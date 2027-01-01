import Xad.Observation

/-! No assumption that the observable is a particular projection. In particular
it can include the entire serialized history. Only integer implications. -/
namespace ZeroPools
open Xad

variable {W V A : Type}

/-- What a public verifier can consistently permit given its entire input. -/
def safe (view : W → V) (ok : W → Prop) (v : V) :=
  ∀ w, view w = v → ok w

theorem maximal {view : W → V} {ok : W → Prop} {gate : V → Prop} :
    (∀ w, gate (view w) → ok w) ↔ ∀ v, gate v → safe view ok v := by
  constructor
  · intro h v accepted w eq
    exact h w (eq.symm ▸ accepted)
  · intro h w accepted
    exact h _ accepted w rfl

/-- A proof/certificate is arbitrary. Soundness and completeness here concern
existence, allowing even an unbounded or privately informed proposer. -/
theorem certificate_iff (view : W → V) (ok : W → Prop) :
    (∃ verify : V → A → Prop, ∀ w, (∃ a, verify (view w) a) ↔ ok w) ↔
      (∀ w, ok w → Nonempty A) ∧
      (∀ w t, view w = view t → ok w → ok t) := by
  constructor
  · rintro ⟨verify,h⟩
    constructor
    · intro w hw
      obtain ⟨a,_⟩ := (h w).mpr hw
      exact ⟨a⟩
    · intro w t eq hw
      rw [← h t, ← eq,h]
      exact hw
  · rintro ⟨inh,agree⟩
    refine ⟨fun v _ => safe view ok v,fun w => ⟨?_,?_⟩⟩
    · rintro ⟨_,h⟩
      exact h w rfl
    · intro hw
      obtain ⟨a⟩ := inh w hw
      exact ⟨a,fun t eq => agree w t eq.symm hw⟩

/-- Private advice that cannot be checked independently cannot resolve a
mixed class under worst-case soundness. Randomness is fixed as part of A. -/
theorem forced_rejection {view : W → V} {ok : W → Prop} {verify : V → A → Prop}
    (sound : ∀ w a, verify (view w) a → ok w)
    {w t : W} (eq : view w = view t) (bad : ¬ok t) :
    ∀ a, ¬verify (view w) a := by
  intro a h
  rw [eq] at h
  exact bad (sound t a h)

/-- A state that can answer every integer threshold on its residual room
identifies it. Only the larger of the two residuals needs to be testable. -/
theorem threshold_separates {view : W → V} {room : W → Nat}
    (verify : V → Nat → A → Prop) (test : Nat → Prop)
    (exactGate : ∀ w d, test d → ((∃ a, verify (view w) d a) ↔ d ≤ room w))
    {w t : W} (same : view w = view t) (le : room w ≤ room t)
    {d : Nat} (allowed : test d) (upper : d ≤ room t) :
    d ≤ room w ∧ room t - room w ≤ room t - d := by
  have fit := (exactGate t d allowed).mpr upper
  rw [← same,exactGate w d allowed] at fit
  omega

/-- Even when tests smaller than the minimum positive debit are unavailable,
every larger room is distinct. Zero and subminimum rooms need not separate. -/
theorem room_partition {view : W → V} {room : W → Nat} (minimum : Nat)
    (verify : V → Nat → A → Prop)
    (gate : ∀ w d, minimum ≤ d → ((∃ a, verify (view w) d a) ↔ d ≤ room w))
    {w t : W} (same : view w = view t) :
    room w = room t ∨ (room w < minimum ∧ room t < minimum) := by
  by_cases a : minimum ≤ room w
  · have h := (gate w _ a).mpr (Nat.le_refl _)
    rw [same,gate t _ a] at h
    have := threshold_separates verify (minimum ≤ ·) gate same h
      (Nat.le_trans a h) (Nat.le_refl _)
    omega
  by_cases b : minimum ≤ room t
  · have h := (gate t _ b).mpr (Nat.le_refl _)
    rw [← same,gate w _ b] at h
    omega
  omega

/-- Independently usable claims at two specified positions under a common
public transcript. The budget may contain slack. -/
structure Claims (V : Type) where
  left : V → Nat → Prop
  right : V → Nat → Prop
  budget : V → Nat

def Claims.safeAt (c : Claims V) (v : V) :=
  ∀ x y, c.left v x → c.right v y → x + y ≤ c.budget v

def Claims.split (c : Claims V) (v : V) (net x : Nat) :=
  x ≤ net ∧ c.left v x ∧ c.right v (net - x)

variable {c : Claims V} {v : V} {net x y : Nat}

/-- Tight diameter bound. slack 0 forces a unique amount, even when
the two truthful histories have different private openings. -/
theorem diameter (h : c.safeAt v) (a : c.split v net x) (b : c.split v net y) :
    net + (max x y - min x y) ≤ c.budget v := by
  have p := h _ _ a.2.1 b.2.2
  have q := h _ _ b.2.1 a.2.2
  have := a.1
  have := b.1
  omega

theorem tight (lo hi net : Nat) (order : lo ≤ hi) (bound : hi ≤ net) :
    ∃ c : Claims Unit, c.safeAt () ∧ c.budget () = net + (hi-lo) ∧
      ∀ x, c.split () net x ↔ lo ≤ x ∧ x ≤ hi := by
  refine ⟨⟨fun _ x => x ≤ hi,fun _ y => y ≤ net - lo,fun _ => net + (hi-lo)⟩,
    ?_, rfl, ?_⟩
  · simp only [Claims.safeAt]
    omega
  · intro x
    simp only [Claims.split]
    omega

/-- A mathematical decoder, with no efficient algorithm assumption. -/
theorem exact_split_decodes (c : Claims V) :
    ∃ read : V → Nat, ∀ v x, c.safeAt v → c.split v (c.budget v) x → read v = x := by
  refine ⟨fun v => @dite Nat (∃ x, c.split v (c.budget v) x) (Classical.propDecidable _)
    (fun h => h.choose) (fun _ => 0), ?_⟩
  intro v x h hx
  have existsX : ∃ y, c.split v (c.budget v) y := ⟨x,hx⟩
  simp only [dif_pos existsX]
  have := diameter h existsX.choose_spec hx
  omega

/-- In a model with no binding to amounts, a complete integer check on
the existing ordinary projection cannot prevent a one-atom excess. -/
theorem projection_limit (gate : Examples.Projection → Prop)
    (complete : ∀ w : Examples.Split, w.positive → w.balanced → gate (Examples.publicView w)) :
    gate (Examples.publicView Examples.extra) ∧
      Examples.resources Examples.extra =
        (finish Examples.before61 Examples.proposal61).stock + 1 :=
  ⟨Examples.public_limit gate complete, Examples.one_atom.2.2.2.2.2⟩

end ZeroPools
