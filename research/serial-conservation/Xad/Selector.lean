import Xad.Algebra

/-! Exact scalar consequences of the normalized one-ring selector.
The coordinates below are for mathematical reasoning. No coordinate
extraction procedure, secret or hardness hypothesis is needed. -/
namespace Xad.Scalar

open Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]

structure Header (F : Type) where
  a : F
  b : F
  m : F
  n : F
  r : F
  x : F
  w : F
  v : F
  shift : F

def Header.t (h : Header F) := h.x - h.a * h.r

structure Correct (h : Header F) : Prop where
  base : h.m = h.a * h.n + h.b
  first : h.r * h.b = h.w + h.shift
  second : h.x * h.b = h.a * h.shift + h.v

/-- After mapping the generators to unit coordinates, z is the
correction pi times the slot denominator. The header makes the second
correction a times z. -/
def Slot (h : Header F) (i s y : F) :=
  ∃ z, h.r * y = (h.w - i * h.n) * s + z ∧
       (h.x - i) * y = (h.v - i * h.m) * s + h.a * z

theorem header_difference {h : Header F} (ok : Correct h) (i : F) :
    (h.v - i * h.m) - h.a * (h.w - i * h.n) = (h.t - i) * h.b := by
  have intercept : h.v - h.a * h.w = h.t * h.b := by
    unfold Header.t
    rw [sub_mul, mul_assoc, ok.first, mul_add, ok.second]
    rw [add_comm (h.a * h.w) (h.a * h.shift), common_pad]
  have slope : i * h.m - h.a * (i * h.n) = i * h.b := by
    rw [mul_front h.a i, ← mul_sub, ok.base, add_comm, add_sub]
  rw [mul_sub, diff_diff, intercept, slope, sub_mul]

theorem slot_zero {h : Header F} {i s y : F} (ok : Correct h)
    (slot : Slot h i s y) : (h.t - i) * (y - h.b * s) = 0 := by
  obtain ⟨z, first, second⟩ := slot
  have common : h.t - i = h.x - i - h.a * h.r := sub_swap _ _ _
  have eq : (h.t - i) * y = ((h.t - i) * h.b) * s := by
    rw [← header_difference ok i, common, sub_mul, mul_assoc, first, second, mul_add,
        sum_diff, sub_self, add_zero, sub_mul (h.v - i * h.m), mul_assoc h.a]
  rw [mul_sub, eq, mul_assoc, sub_self]

def sum (f : F → F) : List F → F
  | [] => 0
  | i :: is => f i + sum f is

theorem sum_difference (u v : F → F) (b : F) (ls : List F) :
    sum (fun i => u i - b * v i) ls = sum u ls - b * sum v ls := by
  induction ls with
  | nil => simp only [sum, mul_zero, sub_zero]
  | cons i is ih => simp only [sum, ih, mul_add, sum_diff]

theorem sum_times (a : F) (u : F → F) (ls : List F) :
    sum (fun i => a * u i) ls = a * sum u ls := by
  induction ls with
  | nil => simp only [sum, mul_zero]
  | cons i is ih => simp only [sum, ih, mul_add]

theorem sum_zero {ls : List F} {f : F → F} (hz : ∀ i ∈ ls, f i = 0) : sum f ls = 0 := by
  induction ls with
  | nil => rfl
  | cons i is ih =>
    rw [sum, hz i (by simp), zero_add]
    exact ih (fun j hj => hz j (by simp [hj]))

theorem sum_at {ls : List F} {t : F} {f : F → F} (nd : ls.Nodup)
    (mem : t ∈ ls) (vanish : ∀ i ∈ ls, i ≠ t → f i = 0) : sum f ls = f t := by
  induction ls with
  | nil => simp at mem
  | cons i is ih =>
    obtain ⟨fresh, tail⟩ := List.nodup_cons.mp nd
    by_cases hit : i = t
    · subst i
      rw [sum, sum_zero (ls := is) (f := f) (by
        intro j hj
        exact vanish j (by simp [hj]) (fun eq => fresh (eq ▸ hj))), add_zero]
    · rw [sum, vanish i (by simp) hit, zero_add]
      exact ih tail ((List.mem_cons.mp mem).resolve_left (Ne.symm hit))
        (fun j hj => vanish j (by simp [hj]))

structure Selector (F : Type) where
  header : Header F
  indices : List F
  s : F → F
  y : F → F

def Selector.point (v : Selector F) := v.header.t
def Selector.weight (v : Selector F) (i : F) := v.y i - v.header.b * v.s i

structure Checked (v : Selector F) : Prop where
  header : Correct v.header
  distinct : v.indices.Nodup
  slots : ∀ i ∈ v.indices, Slot v.header i (v.s i) (v.y i)
  masks : sum v.s v.indices = 0
  values : sum v.y v.indices = 1

theorem off_point {v : Selector F} (ok : Checked v) {i : F} (hi : i ∈ v.indices)
    (diff : i ≠ v.point) : v.weight i = 0 :=
  (mul_eq_zero (slot_zero ok.header (ok.slots i hi))).resolve_left (sub_ne (Ne.symm diff))

theorem one_hot {v : Selector F} (ok : Checked v) :
    v.point ∈ v.indices ∧ v.weight v.point = 1 ∧
      (∀ i ∈ v.indices, i ≠ v.point → v.weight i = 0) := by
  have total : sum v.weight v.indices = 1 := by
    unfold Selector.weight
    rw [sum_difference, ok.masks, ok.values, mul_zero, sub_zero]
  have vanish : ∀ i ∈ v.indices, i ≠ v.point → v.weight i = 0 :=
    fun _ hi ne => off_point ok hi ne
  have mem : v.point ∈ v.indices := by
    by_cases h : v.point ∈ v.indices
    · exact h
    · have hzero := sum_zero (f := v.weight) (ls := v.indices)
        (fun i hi => vanish i hi (fun eq => h (eq ▸ hi)))
      exact False.elim (nontrivial (total.symm.trans hzero))
  exact ⟨mem, (sum_at ok.distinct mem vanish).symm.trans total, vanish⟩

def dot (row w : F → F) := sum (fun i => row i * w i)

theorem read_row {v : Selector F} (ok : Checked v) (row : F → F) :
    dot row v.y v.indices - v.header.b * dot row v.s v.indices = row v.point := by
  obtain ⟨mem, unit, vanish⟩ := one_hot ok
  unfold dot
  rw [← sum_difference, sum_at ok.distinct mem]
  · rw [mul_front v.header.b, ← mul_sub]
    change row v.point * v.weight v.point = row v.point
    rw [unit, mul_one]
  · intro j hj ne
    rw [mul_front v.header.b, ← mul_sub]
    change row j * v.weight j = 0
    rw [vanish j hj ne, mul_zero]

/-- Every checked row has the same selected index. In the normalized
matrix each such row has only one nonzero column. -/
def Row (v : Selector F) (coefficient pad response : F) (row : F → F) :=
  ∃ p, coefficient * pad = p + dot row v.s v.indices ∧
       coefficient * response = v.header.b * p + dot row v.y v.indices

theorem row_equation {v : Selector F} (ok : Checked v) {c l x : F} {row : F → F}
    (check : Row v c l x row) :
    c * (x - v.header.b * l) = row v.point := by
  obtain ⟨p, m, n⟩ := check
  rw [mul_sub, mul_front c, m, n, mul_add, common_pad, read_row ok]

theorem checked_serial {v : Selector F} (ok : Checked v) {l x serial : F} {key : F → F}
    (keys : Row v 1 l x key) (inverse : Row v serial l x (fun _ => 1)) :
    key v.point * serial = 1 := by
  have k := row_equation ok keys
  rw [one_mul] at k
  rw [mul_comm, ← k]
  exact row_equation ok inverse

/-- Serial is a function of the selected key, even across different
rings, masks and headers. -/
theorem serial_unique {v w : Selector F} (a : Checked v) (b : Checked w)
    {l x s m y r : F} {key other : F → F}
    (ka : Row v 1 l x key) (ia : Row v s l x (fun _ => 1))
    (kb : Row w 1 m y other) (ib : Row w r m y (fun _ => 1))
    (same : key v.point = other w.point) : s = r := by
  have eq := checked_serial a ka ia
  rw [same] at eq
  exact (unique_inverse eq (checked_serial b kb ib)).2

end Xad.Scalar
