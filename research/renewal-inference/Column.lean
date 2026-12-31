import Greedy
import Quotation

/-! Connect the public digit plan to the actual normalized equations.
This is a proof about interpreted rows, not deserialization or signing. -/
namespace Renewal.Uniform
open Xad Xad.Classic Xad.Digits Xad.Scalar

def positionOf {F : Type} (e : Entry F) : Place := ⟨e.top,e.weight⟩

theorem row_spans {F : Type} (rows : List (Entry F)) :
    total Place.span (rows.map positionOf) = total Entry.span rows := by
  induction rows with
  | nil => rfl
  | cons e es ih =>
    simp only [List.map_cons,total_cons,ih,Place.span,Entry.span,positionOf,Nat.mul_comm e.top]

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q n : Nat} {m : Encoding F q} {u : Coordinates F}

def Column (m : Encoding F q) (u : Coordinates F) (n : Nat) :=
  ∃ (rows : List (Entry F)) (t half mask : F),
    t ≠ 0 ∧ half + half = 1 ∧
    (∀ e ∈ rows, RowOK m half t e) ∧ rows.map positionOf = schedule n ∧
    t * u.x = m.direction.x * mask ∧
    t * u.y = m.direction.y * mask + (t * (half * m.ofNat (n-1)) + signals m rows)

omit [Laws F] in
theorem equations (pos : 0 < n) (cap : n ≤ capacity) (ok : Column m u n) :
    Equations m u (n-1) := by
  obtain ⟨rows,t,half,pad,nz,halfOk,proof,shape,first,second⟩ := ok
  have length := span_exact (scheduled pos cap)
  rw [← shape,row_spans] at length
  exact ⟨rows,t,half,pad,nz,halfOk,proof,by omega,first,second⟩

/-- The arithmetic witness is read from the one checked column.
It is unique, even if a different normalization witness exists. -/
theorem one_reading (hq : 2^254 ≤ q) (pos : 0 < n) (cap : n ≤ capacity)
    (ok : Column m (u.minus (feePoint m 1)) n) :
    ∃ k, k < n ∧ Ranged m (u.minus (feePoint m 1)) k (n-1) ∧
      ∀ l, l < n → Represents m.direction (u.minus (feePoint m 1)) (m.ofNat l) → l = k := by
  obtain ⟨k,bound,ranged⟩ := name_from_one_column hq (by omega) (equations pos cap ok)
  exact ⟨k,by omega,ranged,fun l h rep => (ranged.name l (by omega) rep).symm⟩

/-- One receipt certificate suffices for both routes. A quote checks the
actual configured net width. The plain route uses n = capacity. -/
def Mode (fee n : Nat) (offer : Option Nat) : Prop :=
  (offer = none ∧ n = capacity) ∨ (offer = some (fee+n) ∧ fee+n ≤ capacity)

omit [Laws F] in
theorem one_receipt {a : Lane F} {issued coords offer}
    (mode : Mode a.fee n offer) (pos : 0 < n) (fee : 2 ≤ a.fee ∧ a.fee ≤ capacity)
    (ring : CheckedRing m issued a.ring)
    (proof : Ranged m ((coords a.out).minus (feePoint m 1)) (a.out.atoms-1) (n-1))
    (positive : 0 < a.out.atoms)
    (transfer : Unchanged m a coords ∨ Converted m a coords) :
    Pricing m issued coords a offer := by
  rcases mode with ⟨rfl,rfl⟩ | ⟨rfl,allowed⟩
  · exact .plain ⟨ring,fee,⟨_,_,(Nat.sub_add_cancel positive).symm,Nat.le_refl _,proof⟩,transfer⟩
  · rw [show a.fee+n = a.fee+1+(n-1) by omega]
    exact .capped ring fee.1 (by omega) (Nat.sub_add_cancel positive).symm proof transfer

/-- For an old output subject to a previous haircut the remainder uses
its own public denominator. It has the large positive-weight shape too. -/
theorem conversion_width {d : Nat} (high : retainedLimit < d) (cap : d ≤ capacity) :
    (schedule d).map Place.top = pattern ∧
      Packing.packed (Packing.converted pattern ((schedule d).map Place.top)) = 13689 := by
  have range : 73 ≤ d := Nat.le_trans (by decide : 73 ≤ retainedLimit) (Nat.le_of_lt high)
  rw [schedule,if_neg (Nat.not_lt.mpr range),(layout range cap).2]
  exact ⟨rfl,Packing.field_cost.2.2.1⟩

end Renewal.Uniform
