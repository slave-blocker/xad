import Xad.Classic
import Xad.DigitRows

/-! The three v14 alphabets. The finite check lists all two-way partitions,
including both choices when two groups have the same size. -/
namespace Xad.Classic
open Poly Scalar Scalar.Laws Digits

def splits : List Nat → List (List Nat × List Nat)
  | [] => [([],[])]
  | a :: xs =>
    let tail := splits xs
    tail.map (fun p => (a :: p.1, p.2)) ++ tail.map (fun p => (p.1, a :: p.2))

theorem split_iff {xs l r} : (l,r) ∈ splits xs ↔ Partition xs l r := by
  induction xs generalizing l r with
  | nil =>
    constructor
    · intro h
      have eq := List.mem_singleton.mp h
      cases eq
      exact .nil
    · intro h
      cases h
      exact List.mem_singleton.mpr rfl
  | cons a xs ih =>
    rw [splits]
    constructor
    · intro h
      rcases List.mem_append.mp h with left | right
      · obtain ⟨⟨u,v⟩,mem,eq⟩ := List.mem_map.mp left
        cases eq
        exact .left (ih.mp mem)
      · obtain ⟨⟨u,v⟩,mem,eq⟩ := List.mem_map.mp right
        cases eq
        exact .right (ih.mp mem)
    · intro p
      cases p with
      | @left _ _ u v h =>
        exact List.mem_append.mpr (.inl (List.mem_map.mpr ⟨_, ih.mpr h, rfl⟩))
      | @right _ _ u v h =>
        exact List.mem_append.mpr (.inr (List.mem_map.mpr ⟨_, ih.mpr h, rfl⟩))

def mass := total (fun x : Nat => x)

structure Alphabet where
  raw : List Nat
  k : Nat
  low : Nat
  top : Nat

def six : Alphabet := ⟨[0,1,2,4], 2, 1, 5⟩
def five : Alphabet := ⟨[0,1,2,3], 2, 1, 4⟩
def bit : Alphabet := ⟨[0,1], 1, 0, 1⟩

def good (a : Alphabet) : Bool :=
  decide (a.raw.length = a.k + a.k ∧ mass a.raw = a.low + a.low + a.top) &&
  ((splits a.raw).all (fun p => decide
    (p.1.length = a.k → a.low ≤ mass p.1 ∧ mass p.1 ≤ a.low + a.top))) &&
  ((List.range (a.top + 1)).all (fun d => (splits a.raw).any (fun p =>
    decide (p.1.length = a.k ∧ mass p.1 = a.low + d))))

theorem classic_tables : good six ∧ good five ∧ good bit := by decide

theorem limits {a : Alphabet} (ok : good a) :
    a.raw.length = a.k + a.k ∧ mass a.raw = a.low + a.low + a.top := by
  simp only [good, Bool.and_eq_true, decide_eq_true_eq] at ok
  exact ok.1.1

theorem table_sound {a : Alphabet} (ok : good a) {l r : List Nat}
    (part : Partition a.raw l r) (len : l.length = a.k) :
    ∃ d : Nat, d ≤ a.top ∧ mass l = a.low + d := by
  simp only [good, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq] at ok
  have bound := ok.1.2 (l,r) (split_iff.mpr part) len
  change a.low ≤ mass l ∧ mass l ≤ a.low + a.top at bound
  exact ⟨mass l - a.low, by omega, by omega⟩

theorem table_complete {a : Alphabet} (ok : good a) {d : Nat} (hd : d ≤ a.top) :
    ∃ l r, Partition a.raw l r ∧ l.length = a.k ∧ mass l = a.low + d := by
  simp only [good, Bool.and_eq_true, List.all_eq_true, List.any_eq_true, decide_eq_true_eq] at ok
  obtain ⟨⟨l,r⟩,mem,yes⟩ := ok.2 d (List.mem_range.mpr (by omega))
  exact ⟨l,r,split_iff.mp mem,yes⟩

theorem partition_size {α : Type} {a l r : List α} (part : Partition a l r) :
    a.length = l.length + r.length := by
  induction part <;> simp only [List.length_cons, List.length_nil] <;> omega

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

theorem partition_sum {a l r : List F} (part : Partition a l r) :
    Poly.sum a = Poly.sum l + Poly.sum r := by
  induction part with
  | nil => simp [Poly.sum, add_zero]
  | left _ ih => rw [Poly.sum, ih, Poly.sum, add_assoc]
  | @right x _ _ _ _ ih => rw [Poly.sum, ih, Poly.sum, ← add_assoc, add_comm x, add_assoc]

theorem center_sum (m : Encoding F q) (avg : F) (xs : List Nat) :
    Poly.sum (xs.map (fun z => m.ofNat z - avg)) = m.ofNat (mass xs) - m.ofNat xs.length * avg := by
  induction xs with
  | nil => simp [mass, Poly.sum, m.zero, zero_mul, sub_zero]
  | cons a xs ih =>
    rw [List.map_cons, Poly.sum, ih]
    change _ = m.ofNat (a + mass xs) - m.ofNat (xs.length + 1) * avg
    rw [m.plus, m.plus, m.unit, mul_comm (_ + _) avg, mul_add, mul_one, add_comm _ avg,
      mul_comm avg, sum_diff]

theorem half_total {x h : F} (hh : h + h = 1) : h * (x+x) = x := by
  rw [mul_add, mul_comm h x, ← mul_add, hh, mul_one]

theorem centered_table {e : Entry F} {a : Alphabet} {avg half : F}
    (ok : good a) (hh : half + half = 1)
    (centered : e.alphabet = a.raw.map (fun z => m.ofNat z - avg))
    (top : e.top = a.top) (size : e.left.length = a.k)
    (mean : m.ofNat a.raw.length * avg = m.ofNat (mass a.raw)) :
    Table m half e := by
  intro l r part length
  have sums := partition_sum part
  rw [centered, center_sum, mean, sub_self] at sums
  rw [centered] at part
  obtain ⟨x,y,p,rfl,rfl⟩ := unmapped part
  rw [List.length_map, size] at length
  obtain ⟨d,hd,low⟩ := table_sound ok p length
  obtain ⟨double,full⟩ := limits ok
  have avgK : m.ofNat a.k * avg = m.ofNat a.low + half * m.ofNat a.top := by
    have eq := congrArg (fun z => half * z) mean
    dsimp only at eq
    rw [double, m.plus, mul_comm (_+_) avg, mul_add, half_total hh,
      mul_comm avg, full, m.plus, m.plus, mul_add half, half_total hh] at eq
    exact eq
  refine ⟨d,by rw [top]; exact hd, ?_, ?_⟩
  · rw [center_sum, low, m.plus, length, avgK, top, common_pad]
  · apply eq_sub_of_add
    rw [add_comm]
    exact sums.symm

end Xad.Classic
