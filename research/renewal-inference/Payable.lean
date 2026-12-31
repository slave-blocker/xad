import Offsets

/-! A fee and an optional public gross ceiling restrict which old
amounts can pay for a positive solo renewal. Keep every member in the
ring, including members whose interval contains zero. -/
namespace Renewal.Payable
open Xad Offsets Disclosure

/-- Last possible raw amount, clipped to a nonempty public hull.
If no amount is affordable, the endpoints below still agree. -/
def last (g top : Nat) (b : Range) :=
  max b.lo (min b.hi (lower g (top+1)-1))

def first (g fee top : Nat) (b : Range) :=
  min (last g top b) (max b.lo (lower g (fee+1)))

def amount (g top : Nat) (b : Range) := loss g (last g top b)

def test (g fee top : Nat) (b : Range) : Bool :=
  decide (b.lo ≤ b.hi ∧ b.hi ≤ capacity ∧
    loss g (first g fee top b) = amount g top b)

def ready (g fee top : Nat) (t : Table) (slots : List Nat) : Bool :=
  slots.length == 16 && slots.all fun i => test g fee top (lookup i t)

theorem endpoints {g fee top : Nat} {b : Range} (ord : b.lo ≤ b.hi) :
    b.Has (first g fee top b) ∧ b.Has (last g top b) ∧
      first g fee top b ≤ last g top b := by
  unfold Range.Has first last
  omega

theorem upper (g top x : Nat) :
    x ≤ lower g (top+1)-1 ↔ cutAmount g x ≤ top := by
  have pos := lower_pos g top
  have eq := lower_spec g (top+1) x
  omega

/-- Any eligible source pays exactly the precomputed offset, and the
offset equation cannot admit an ineligible source. In particular a
zero cannot wrap around to a positive payment. -/
theorem exact {g fee top x pay : Nat} {b : Range}
    (pass : test g fee top b = true) (mem : b.Has x)
    (low : fee < pay) (high : pay ≤ top) :
    x = pay + amount g top b ↔ cutAmount g x = pay := by
  simp only [test,decide_eq_true_eq] at pass
  have a := lower_spec g (fee+1) x
  have z := upper g top x
  have eq := charged g x
  have below := loss_mono (x := x) (y := first g fee top b)
  have above := loss_mono (x := last g top b) (y := x)
  have fwd := loss_mono (x := first g fee top b) (y := x)
  have rev := loss_mono (x := x) (y := last g top b)
  have before : x < first g fee top b → cutAmount g x ≤ fee := by
    unfold first last
    have := mem.1
    omega
  have after : last g top b < x → top < cutAmount g x := by
    unfold last
    have := mem.2
    omega
  unfold amount at *
  rcases Nat.lt_or_ge x (first g fee top b) with left | ge
  · have := before left
    have := below (Nat.le_of_lt left) g
    omega
  rcases Nat.lt_or_ge (last g top b) x with right | le
  · have := after right
    have := above (Nat.le_of_lt right) g
    omega
  have := fwd ge g
  have := rev le g
  omega

/-- The test is complete for this kind of adjustment. Every interval
admitting a single constant charge for every payable value passes. -/
theorem criterion {g fee top : Nat} {b : Range}
    (ord : b.lo ≤ b.hi) (small : b.hi ≤ capacity) :
    test g fee top b = true ↔ ∃ k, ∀ x, b.Has x →
      fee < cutAmount g x → cutAmount g x ≤ top → loss g x = k := by
  constructor
  · intro pass
    refine ⟨amount g top b,?_⟩
    intro x h low high
    have eq := (exact pass h low high).mpr rfl
    have := charged g x
    omega
  · rintro ⟨k,same⟩
    simp only [test,decide_eq_true_eq]
    refine ⟨ord,small,?_⟩
    obtain ⟨a,z,le⟩ := endpoints (g := g) (fee := fee) (top := top) ord
    unfold amount
    rcases Nat.eq_or_lt_of_le le with eq | lt
    · rw [eq]
    have low : lower g (fee+1) ≤ first g fee top b := by
      unfold first at *
      omega
    have high : last g top b ≤ lower g (top+1)-1 := by
      unfold first last at *
      omega
    rw [same _ a ((lower_spec _ _ _).mp low) ((upper _ _ _).mp (Nat.le_trans le high)),
      same _ z ((lower_spec _ _ _).mp (Nat.le_trans low le)) ((upper _ _ _).mp high)]

theorem small_cut {g fee top : Nat} {b : Range} (ord : b.lo ≤ b.hi)
    (small : b.hi ≤ 16502) (cut : retainedLimit < g) (limit : g ≤ retainedLimit+11052329) :
    test g fee top b = true := by
  apply (criterion ord (Nat.le_trans small (by decide))).mpr
  refine ⟨1,?_⟩
  intro x mem positive _
  have lt := OrdinalSerial.cut_subset g x
  have hi := Nat.le_trans mem.2 small
  have one := near (b := ⟨1,16502⟩) (by decide) (by decide) (Nat.le_refl _) cut limit
  have eq := (deduction_iff (b := ⟨1,16502⟩) (by decide)).mp one x ⟨by change 1 ≤ x; omega,hi⟩
  have := charged g x
  omega

theorem examples :
    test (retainedLimit+11052329) 2 capacity ⟨0,16502⟩ = true ∧
    test (retainedLimit+11052330) 2 capacity ⟨0,16502⟩ = false ∧
    test (retainedLimit+11052330) 2 16499 ⟨0,16502⟩ = true ∧
    test capacity 2 capacity ⟨0,2⟩ = true ∧
    test capacity 2 capacity ⟨0,capacity⟩ = false := by decide

end Renewal.Payable
