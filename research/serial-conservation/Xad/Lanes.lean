import Xad.Evidence

/-! Each renewal is a separate one-input proof. The public gross total is
then bound to all new outputs plus their fees. No assignment search is used. -/
namespace Xad
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

def multiply (a : Coordinates F) (z : F) : Coordinates F := ⟨a.x * z, a.y * z⟩

theorem scale_value {u : Coordinates F} {a : Nat}
    (hu : Represents m.direction u (m.ofNat a)) (k : Nat) :
    Represents m.direction (multiply u (m.ofNat k)) (m.ofNat (a * k)) := by
  unfold Represents at *
  rw [m.times, ← mul_assoc, ← hu]
  simp only [Coordinates.proj, projection, multiply, sub_mul, mul_assoc]

structure Lane (F : Type) where
  ring : RingData F
  out : Coin
  fee : Nat

def Lane.pay (a : Lane F) := a.out.atoms + a.fee
def Lane.target (m : Encoding F q) (coords : Coin → Coordinates F) (a : Lane F) :=
  creditTotal m coords a.fee [a.out]

/-- A reduction uses the amount before scaling in the selector. The new
payment, its fee and the independently ranged remainder satisfy the
dividend relation in the scalar coordinates. -/
def Converted (m : Encoding F q) (a : Lane F) (coords : Coin → Coordinates F) :=
  ∃ (prior : Coordinates F) (l x : F) (k d r : Nat),
    k ≤ capacity ∧ d ≤ capacity ∧ 0 < d ∧
    (∀ i ∈ a.ring.v.indices, a.ring.effective i = a.ring.original i * k / d) ∧
    DeltaRows a.ring.v m.direction l x (a.ring.delta prior) ∧
    Digits.Ranged m
      ((multiply prior (m.ofNat k)).minus (multiply (a.target m coords) (m.ofNat d)))
      r (d - 1)

def Unchanged (m : Encoding F q) (a : Lane F) (coords : Coin → Coordinates F) :=
  Current a.ring ∧ ∃ l x,
    DeltaRows a.ring.v m.direction l x (a.ring.delta (a.target m coords))

structure CheckedLane (m : Encoding F q) (issued : List Coin) (coords : Coin → Coordinates F)
    (a : Lane F) : Prop where
  ring : CheckedRing m issued a.ring
  fee : a.fee ≤ capacity
  output : CreditCheck m [a.out] coords
  result : Unchanged m a coords ∨ Converted m a coords

theorem convert_paid {a : Lane F} {issued coords} (hq : 2^254 ≤ q)
    (ring : CheckedRing m issued a.ring) (fee : a.fee ≤ capacity)
    (out : CreditCheck m [a.out] coords) (conv : Converted m a coords) :
    a.ring.effective a.ring.v.point = a.pay := by
  obtain ⟨prior, l, x, k, d, r, hk, hd, pos, age, rows, ranged⟩ := conv
  obtain ⟨hw,rem⟩ := Digits.ranged_value ranged
  have mem := (one_hot ring.selector).1
  have hr := digit_witness_le hw
  have range := credit_cap (out.ranges a.out (by simp))
  have paid : a.pay ≤ 2 * capacity := by unfold Lane.pay; omega
  have source := ring.values _ mem
  have selected : Represents m.direction prior (m.ofNat (a.ring.original a.ring.v.point)) := by
    have z : m.direction.proj (prior.minus (a.ring.binding a.ring.v.point)) = 0 := by
      apply project_residual (r := 1) nontrivial (pad := x - a.ring.v.header.b * l)
      · rw [one_mul]; exact (row_equation ring.selector rows.1).symm
      · rw [one_mul]; exact (row_equation ring.selector rows.2).symm
    rw [projection_sub] at z
    exact (eq_of_diff_zero z).trans source
  have pay : Represents m.direction (a.target m coords) (m.ofNat a.pay) := by
    simpa [Lane.target, Lane.pay, value] using target_value out a.fee
  have main := rep_diff (scale_value selected k) (scale_value pay d)
  have scalar := cancel m.nonzero (main.symm.trans rem)
  have dividend := sub_add (m.ofNat (a.ring.original a.ring.v.point * k)) (m.ofNat (a.pay * d))
  rw [scalar, add_comm, ← m.plus] at dividend
  rw [age _ mem]
  exact conversion_quotient hq (ring.oldRange _ mem) paid hk hd (by omega)
    (m.modulus dividend.symm)

theorem lane_exact {a : Lane F} {issued coords} (hq : 2^254 ≤ q)
    (h : CheckedLane m issued coords a) :
    (a.ring.chosen m).source.atoms = a.out.atoms + a.fee := by
  rcases h.result with ⟨current, l, x, eq⟩ | adjusted
  · have target : Represents m.direction (a.target m coords) (m.ofNat a.pay) := by
      simpa [Lane.target, Lane.pay, value] using target_value h.output a.fee
    have same := single_projection h.ring target eq
    have mem := (one_hot h.ring.selector).1
    rw [current _ mem] at same
    have new := credit_cap (h.output.ranges a.out (by simp))
    have fee := h.fee
    have eff := h.ring.effRange _ mem
    change a.ring.effective a.ring.v.point = a.out.atoms + a.fee
    unfold Lane.pay at same
    exact lift_transfer hq (by omega) (by omega) same
  · exact convert_paid hq h.ring h.fee h.output adjusted

def debits (m : Encoding F q) (lanes : List (Lane F)) := lanes.map (fun a => a.ring.chosen m)

theorem lane_sum {issued coords} {lanes : List (Lane F)} (hq : 2^254 ≤ q)
    (ok : ∀ a ∈ lanes, CheckedLane m issued coords a) :
    value (selected (debits m lanes)) = value (lanes.map Lane.out) + total Lane.fee lanes := by
  induction lanes with
  | nil => rfl
  | cons a xs ih =>
    have step := lane_exact hq (ok a (by simp))
    have rest := ih (fun z hz => ok z (by simp [hz]))
    change (a.ring.chosen m).source.atoms + value (selected (debits m xs)) =
      (a.out.atoms + value (xs.map Lane.out)) + (a.fee + total Lane.fee xs)
    omega

omit [Laws F] in
theorem lane_outputs {issued coords} {lanes : List (Lane F)}
    (ok : ∀ a ∈ lanes, CheckedLane m issued coords a) :
    CreditCheck m (lanes.map Lane.out) coords := by
  constructor
  intro c hc
  obtain ⟨a, ha, rfl⟩ := List.mem_map.mp hc
  exact (ok a ha).output.checked a.out (by simp)

theorem lane_inputs {issued coords} {lanes : List (Lane F)}
    (ok : ∀ a ∈ lanes, CheckedLane m issued coords a) :
    ∀ p ∈ debits m lanes, Debitable issued p := by
  intro p hp
  obtain ⟨a, ha, rfl⟩ := List.mem_map.mp hp
  exact read_candidate (ok a ha).ring

end Xad
