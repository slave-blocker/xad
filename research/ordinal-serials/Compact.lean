import Ordinals

/-! A renewal can certify net minus one against any smaller bound.
The unchanged source equations only need the resulting range and value.
The conversion argument below adapts the pinned Xad.Lanes.convert_paid. -/
namespace OrdinalSerial
open Xad Xad.Scalar Xad.Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

structure Receipt (m : Encoding F q) (u : Coordinates F) (c : Coin) : Prop where
  positive : 0 < c.atoms
  cap : c.atoms ≤ capacity
  amount : Represents m.direction u (m.ofNat c.atoms)

/-- The witness name is pinned to the checked coordinates, as in
Xad.Digits.Ranged. No independent receipt value is trusted. -/
def Certified (m : Encoding F q) (u : Coordinates F) (c : Coin) :=
  ∃ k top, c.atoms = k+1 ∧ top ≤ capacity-1 ∧
    Digits.Ranged m (u.minus (feePoint m 1)) k top

/-- The amount of the receipt is defined by the checked projection. -/
theorem smaller_range {u : Coordinates F} {top : Nat} (hq : 2^254 ≤ q) (lim : top ≤ capacity-1)
    (cert : Digits.Equations m (u.minus (feePoint m 1)) top) (slot : Nat) (tag : Tag) :
    ∃ n, Certified m u ⟨slot,tag,n⟩ ∧ n ≤ top+1 := by
  obtain ⟨k,digits,rep⟩ := Digits.normalized_value cert
  have bound := digit_witness_le digits
  have upper := safe_field_limits.1
  have small : top < q := by omega
  exact ⟨k+1,⟨k,top,rfl,lim,Digits.canonical_name cert small (by omega) rep⟩,by omega⟩

theorem certify {u : Coordinates F} {c : Coin} (proof : Certified m u c) :
    Receipt m u c := by
  obtain ⟨k,top,eq,lim,cert⟩ := proof
  obtain ⟨digits,rep⟩ := Digits.ranged_value cert
  have bound := digit_witness_le digits
  have one : Represents m.direction (feePoint m 1) (m.ofNat 1) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
  have sum := rep_sum rep one
  unfold Represents at sum
  rw [projection_add,projection_sub,sub_add,← m.plus,← eq] at sum
  have pos : 0 < capacity := by decide
  exact ⟨by omega,by omega,sum⟩

structure RenewalLane (m : Encoding F q) (issued : List Coin) (coords : Coin → Coordinates F)
    (a : Lane F) : Prop where
  ring : CheckedRing m issued a.ring
  fee : 2 ≤ a.fee ∧ a.fee ≤ capacity
  proof : Certified m (coords a.out) a.out
  result : Unchanged m a coords ∨ Converted m a coords

theorem RenewalLane.receipt {a : Lane F} {issued coords}
    (h : RenewalLane m issued coords a) : Receipt m (coords a.out) a.out := certify h.proof

theorem renewal_target {a : Lane F} {issued coords} (h : RenewalLane m issued coords a) :
    Represents m.direction (a.target m coords) (m.ofNat a.pay) := by
  have fee : Represents m.direction (feePoint m a.fee) (m.ofNat a.fee) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
  rw [Lane.pay,m.plus]
  exact rep_sum h.receipt.amount fee

theorem exact_lane {a : Lane F} {issued coords} (hq : 2^254 ≤ q)
    (h : RenewalLane m issued coords a) :
    (a.ring.chosen m).source.atoms = a.out.atoms + a.fee := by
  have ring := h.ring
  have pay := renewal_target h
  have mem := (one_hot ring.selector).1
  have fee := h.fee.2
  have range := h.receipt.cap
  have paid : a.pay ≤ 2 * capacity := by unfold Lane.pay; omega
  change a.ring.effective a.ring.v.point = a.pay
  rcases h.result with ⟨current,l,x,eq⟩ | adjusted
  · have same := single_projection ring pay eq
    rw [current _ mem] at same
    have eff := ring.effRange _ mem
    exact lift_transfer hq (by omega) (by omega) same
  obtain ⟨prior,l,x,k,d,r,hk,hd,pos,age,rows,ranged⟩ := adjusted
  obtain ⟨hw,rem⟩ := Digits.ranged_value ranged
  have hr := digit_witness_le hw
  have selected : Represents m.direction prior (m.ofNat (a.ring.original a.ring.v.point)) := by
    have z : m.direction.proj (prior.minus (a.ring.binding a.ring.v.point)) = 0 := by
      apply project_residual (r := 1) nontrivial (pad := x - a.ring.v.header.b * l)
      · rw [one_mul]; exact (row_equation ring.selector rows.1).symm
      · rw [one_mul]; exact (row_equation ring.selector rows.2).symm
    rw [projection_sub] at z
    exact (eq_of_diff_zero z).trans (ring.values _ mem)
  have main := rep_diff (scale_value selected k) (scale_value pay d)
  have scalar := cancel m.nonzero (main.symm.trans rem)
  have dividend := sub_add (m.ofNat (a.ring.original a.ring.v.point * k)) (m.ofNat (a.pay * d))
  rw [scalar, add_comm, ← m.plus] at dividend
  rw [age _ mem]
  exact conversion_quotient hq (ring.oldRange _ mem) paid hk hd (by omega)
    (m.modulus dividend.symm)

theorem renewal_sum {issued coords} {lanes : List (Lane F)} (hq : 2^254 ≤ q)
    (ok : ∀ a ∈ lanes, RenewalLane m issued coords a) :
    value (selected (debits m lanes)) = value (lanes.map Lane.out) + total Lane.fee lanes := by
  induction lanes with
  | nil => rfl
  | cons a xs ih =>
    have step := exact_lane hq (ok a (by simp))
    have rest := ih (fun z hz => ok z (by simp [hz]))
    change (a.ring.chosen m).source.atoms + value (selected (debits m xs)) =
      (a.out.atoms + value (xs.map Lane.out)) + (a.fee + total Lane.fee xs)
    omega

theorem renewal_target_sum {issued coords} {lanes : List (Lane F)}
    (ok : ∀ a ∈ lanes, RenewalLane m issued coords a) (fee : Nat) :
    Represents m.direction (creditTotal m coords fee (lanes.map Lane.out))
      (m.ofNat (value (lanes.map Lane.out) + fee)) := by
  induction lanes with
  | nil =>
    simp only [List.map_nil,value,total_nil,Nat.zero_add,creditTotal,feePoint,
      Represents,Coordinates.proj,projection,mul_zero,sub_zero]
  | cons a xs ih =>
    change Represents _ ((coords a.out).plus _)
      (m.ofNat (a.out.atoms + value (xs.map Lane.out) + fee))
    rw [Nat.add_assoc,m.plus]
    exact rep_sum (ok a (by simp)).receipt.amount (ih (fun z hz => ok z (by simp [hz])))

end OrdinalSerial
