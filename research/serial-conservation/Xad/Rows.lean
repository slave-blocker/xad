import Xad.Selector

/-! Payment rows, paired amount rows and explicit locks. The coordinates
are the exact scalar interpretation of checked group equations. -/
namespace Xad.Scalar

open Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]

structure Coordinates (F : Type) where
  x : F
  y : F

def Coordinates.plus (u v : Coordinates F) : Coordinates F := ⟨u.x + v.x, u.y + v.y⟩
def Coordinates.minus (u v : Coordinates F) : Coordinates F := ⟨u.x - v.x, u.y - v.y⟩
def Coordinates.proj (d v : Coordinates F) := projection d.x d.y v.x v.y

def Represents (d u : Coordinates F) (z : F) := d.proj u = d.x * z

theorem projection_add (d u v : Coordinates F) :
    d.proj (u.plus v) = d.proj u + d.proj v := by
  simp only [Coordinates.proj, Coordinates.plus, projection, mul_add, sum_diff]

theorem projection_sub (d u v : Coordinates F) :
    d.proj (u.minus v) = d.proj u - d.proj v := by
  simp only [Coordinates.proj, Coordinates.minus, projection, mul_sub]
  exact diff_diff _ _ _ _

theorem rep_sum {d u v : Coordinates F} {s t : F}
    (hu : Represents d u s) (hv : Represents d v t) : Represents d (u.plus v) (s + t) := by
  unfold Represents at *
  rw [projection_add, hu, hv, mul_add]

theorem rep_diff {d u v : Coordinates F} {s t : F}
    (hu : Represents d u s) (hv : Represents d v t) : Represents d (u.minus v) (s - t) := by
  unfold Represents at *
  rw [projection_sub, hu, hv, mul_sub]

theorem zero_only {d u : Coordinates F} {z : F} (nz : d.x ≠ 0)
    (rep : Represents d u z) (hz : d.proj u = 0) : z = 0 :=
  cancel nz (rep.symm.trans (hz.trans (mul_zero _).symm))

theorem eq_of_diff_zero {x y : F} (hz : x - y = 0) : x = y := by
  have eq := sub_add x y
  rw [hz, zero_add] at eq
  exact eq.symm

def DeltaRows (v : Selector F) (d : Coordinates F) (l x : F) (row : F → Coordinates F) :=
  Row v d.x l x (fun i => (row i).x) ∧ Row v d.y l x (fun i => (row i).y)

theorem one_amount {v : Selector F} {d : Coordinates F} {l x : F}
    {row : F → Coordinates F} {target source : F} (ok : Checked v)
    (nz : d.x ≠ 0) (eq : DeltaRows v d l x row)
    (rep : Represents d (row v.point) (target - source)) : target = source := by
  apply eq_of_diff_zero
  apply zero_only nz rep
  apply project_residual (r := 1) nontrivial (pad := x - v.header.b * l)
  · rw [one_mul]
    exact (row_equation ok eq.1).symm
  · rw [one_mul]
    exact (row_equation ok eq.2).symm

/-- Two selector lists share the blind b and the two equations use the
same correction. Only their sum appears on the right-hand side. -/
def Joint (v w : Selector F) (c l x : F) (f g : F → F) :=
  ∃ p, c * l = p + (dot f v.s v.indices + dot g w.s w.indices) ∧
       c * x = v.header.b * p + (dot f v.y v.indices + dot g w.y w.indices)

theorem joint_row {v w : Selector F} (a : Checked v) (b : Checked w)
    (shared : v.header.b = w.header.b) {c l x : F} {f g : F → F} (eq : Joint v w c l x f g) :
    c * (x - v.header.b * l) = f v.point + g w.point := by
  obtain ⟨p, m, n⟩ := eq
  rw [mul_sub, mul_front c, m, n, mul_add, common_pad, mul_add, sum_diff,
    read_row a, shared, read_row b]

def JointDelta (v w : Selector F) (d : Coordinates F) (l x : F)
    (f g : F → Coordinates F) :=
  Joint v w d.x l x (fun i => (f i).x) (fun j => (g j).x) ∧
  Joint v w d.y l x (fun i => (f i).y) (fun j => (g j).y)

theorem two_amounts {v w : Selector F} {d : Coordinates F} {l x : F}
    {f g : F → Coordinates F} {t₁ t₂ s₁ s₂ : F} (a : Checked v) (b : Checked w)
    (shared : v.header.b = w.header.b) (nz : d.x ≠ 0) (eq : JointDelta v w d l x f g)
    (first : Represents d (f v.point) (t₁ - s₁))
    (second : Represents d (g w.point) (t₂ - s₂)) : t₁ + t₂ = s₁ + s₂ := by
  have rep := rep_sum first second
  rw [← sum_diff] at rep
  apply eq_of_diff_zero
  apply zero_only nz rep
  apply project_residual (r := 1) nontrivial (pad := x - v.header.b * l)
  · rw [one_mul]
    exact (joint_row a b shared eq.1).symm
  · rw [one_mul]
    exact (joint_row a b shared eq.2).symm

theorem lock_amount {d a b : Coordinates F} {r pad source target : F}
    (nz : d.x ≠ 0) (hr : r ≠ 0) (first : Represents d a source) (second : Represents d b target)
    (hx : r * (a.x - b.x) = d.x * pad) (hy : r * (a.y - b.y) = d.y * pad) :
    source = target :=
  eq_of_diff_zero (zero_only nz (rep_diff first second) (project_residual hr hx hy))

end Xad.Scalar
