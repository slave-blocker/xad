import Single

/-! A retained index need not store both original and reduced bounds.
Store the original slot hull, the single public denominator for that
period, and the usual aggregate totals of the reduced table. -/
namespace Renewal.Stored
open Xad

def scale (g : Nat) (b : Range) : Range :=
  if b.lo ≤ b.hi then ⟨cutAmount g b.lo,cutAmount g b.hi⟩ else .empty

theorem empty (g) : scale g .empty = .empty := by
  simp [scale,Range.empty,capacity]

theorem hull_empty {b : Range} (le : b.lo ≤ capacity) : b.hull .empty = b := by
  simp [Range.hull,Range.empty,Nat.min_eq_left le]

theorem scale_hull {x y : Range} (a : x.lo ≤ x.hi) (b : y.lo ≤ y.hi) (g) :
    scale g (x.hull y) = (scale g x).hull (scale g y) := by
  have ord : min x.lo y.lo ≤ max x.hi y.hi := by omega
  simp only [scale,Range.hull,if_pos ord,if_pos a,if_pos b]
  congr 1
  · rcases Nat.le_total x.lo y.lo with h | h
    · rw [Nat.min_eq_left h,Nat.min_eq_left (cut_mono h g)]
    · rw [Nat.min_eq_right h,Nat.min_eq_right (cut_mono h g)]
  · rcases Nat.le_total x.hi y.hi with h | h
    · rw [Nat.max_eq_right h,Nat.max_eq_right (cut_mono h g)]
    · rw [Nat.max_eq_left h,Nat.max_eq_left (cut_mono h g)]

theorem found {t : Table} (ordered : ∀ r ∈ t, r.span.lo ≤ r.span.hi) (key : Nat) :
    lookup key t = .empty ∨ (lookup key t).lo ≤ (lookup key t).hi := by
  induction t with
  | nil => exact .inl rfl
  | cons r t ih =>
    rw [lookup]
    split
    · have h := ordered r (by simp)
      right
      simp only [Range.hull]
      omega
    · exact ih (fun z hz => ordered z (by simp [hz]))

theorem lookup_price {t : Table} (ordered : ∀ r ∈ t, r.span.lo ≤ r.span.hi)
    (small : Small capacity t) (key g : Nat) :
    scale g (lookup key t) = lookup key (t.map (price g)) := by
  induction t with
  | nil => exact empty g
  | cons r t ih =>
    have tail : ∀ z ∈ t, z.span.lo ≤ z.span.hi := fun z hz => ordered z (by simp [hz])
    have rest := ih tail (fun z hz => small z (by simp [hz]))
    have h := ordered r (by simp)
    have cap := Nat.le_trans h (small r (by simp))
    have priced : scale g r.span = (price g r).span := by simp [scale,price,h]
    simp only [List.map_cons,lookup,show (price g r).slot = r.slot from rfl,← rest]
    split
    · rcases found tail key with miss | hit
      · rw [miss,empty,hull_empty cap,priced]
        exact (hull_empty (b := (price g r).span)
          (Nat.le_trans (OrdinalSerial.cut_subset _ _) cap)).symm
      · rw [scale_hull h hit,priced]
    · rfl

structure Retained where
  rows : Fast.Index
  denominator : Nat
  totals : Fast.Totals
  left : Nat

def keep (c : Catalog) (g : Nat) : Retained :=
  ⟨Fast.index c.table,g,Fast.summary (c.table.map (price g)),c.left⟩

def get (a : Retained) (slot : Nat) := scale a.denominator (Fast.get a.rows slot)

def ready (a : Retained) (fee top : Nat) (slots : List Nat) : Bool :=
  slots.length == 16 &&
    slots.all fun i => Payable.test a.denominator fee top (Fast.get a.rows i)

def shift (a : Retained) (top i : Nat) :=
  Payable.amount a.denominator top (Fast.get a.rows i)

/-- Equality of every lookup, with exact agreement on duplicate and
absent slots. The count and cached totals use the priced table. -/
theorem one_index {c : Catalog} {cs} (align : Aligned c.table cs)
    (small : Small capacity c.table) (g fee top : Nat) (slots : List Nat) :
    (∀ i, get (keep c g) i = Fast.get (Fast.archive (c.reduce g)).rows i) ∧
    (keep c g).totals = (Fast.archive (c.reduce g)).totals ∧
    (keep c g).left = (Fast.archive (c.reduce g)).left ∧
    ready (keep c g) fee top slots = Payable.ready g fee top c.table slots ∧
    ∀ i, shift (keep c g) top i = Payable.amount g top (lookup i c.table) := by
  refine ⟨?_,rfl,rfl,?_,?_⟩
  · intro i
    simp only [get,keep,Fast.get_index,Fast.archive,Catalog.reduce]
    exact lookup_price (valid_table align) small i g
  · simp only [ready,keep,Fast.get_index,Payable.ready]
  · intro i; simp only [shift,keep,Fast.get_index]

end Renewal.Stored
