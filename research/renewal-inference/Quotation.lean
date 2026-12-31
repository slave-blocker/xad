import Bounds

/-! A capped receipt reuses its single positive-credit certificate.
The cap is a public input to the verifier, never an amount supplied as
unverified advice. The unrestricted path remains available separately. -/
namespace Renewal
open Xad Xad.Scalar OrdinalSerial
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {issued : List Coin}
variable {a : Lane F} {coords : Coin → Coordinates F} {offer : Option Nat}

inductive Pricing (m : Encoding F q) (issued : List Coin) (coords : Coin → Coordinates F)
    (a : Lane F) : Option Nat → Prop
  | plain : RenewalLane m issued coords a → Pricing m issued coords a none
  | capped {n top} :
      CheckedRing m issued a.ring → 2 ≤ a.fee → a.fee + 1 + top ≤ capacity →
      a.out.atoms = n+1 →
      Digits.Ranged m ((coords a.out).minus (feePoint m 1)) n top →
      (Unchanged m a coords ∨ Converted m a coords) →
      Pricing m issued coords a (some (a.fee + 1 + top))

omit [Laws F] in
theorem Pricing.lane (ok : Pricing m issued coords a offer) :
    RenewalLane m issued coords a := by
  cases ok with
  | plain h => exact h
  | capped ring fee bound eq proof result =>
    exact ⟨ring,⟨fee,by omega⟩,⟨_,_,eq,by omega,proof⟩,result⟩

theorem Pricing.bound {k} (ok : Pricing m issued coords a (some k)) :
    a.out.atoms + a.fee ≤ k := by
  cases ok with
  | capped _ _ _ eq proof _ =>
    have := digit_witness_le (Digits.ranged_value proof).1
    omega

/-- This creates the interpreted receipt name directly from the
certificate. No extra payment amount or proof of the cap is needed. -/
theorem name_from_one_column {u : Coordinates F} {top : Nat} (hq : 2^254 ≤ q)
    (cap : top ≤ capacity-1) (proof : Digits.Equations m (u.minus (feePoint m 1)) top) :
    ∃ n, n ≤ top ∧ Digits.Ranged m (u.minus (feePoint m 1)) n top := by
  obtain ⟨n,digits,rep⟩ := Digits.normalized_value proof
  have bound := digit_witness_le digits
  have room := safe_field_limits.1
  exact ⟨n,bound,Digits.canonical_name proof (by omega) (by omega) rep⟩

end Renewal
