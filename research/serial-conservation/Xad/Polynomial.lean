import Xad.Algebra

/-! Elementary monic polynomial arithmetic over any scalar domain.
A list [c0, ..., c(n-1)] represents c0 + ... + X^n, leading one implicit.
Coefficient streams are zero above their degree. Equality is coefficientwise,
so no finite-field interpolation hypothesis is used. -/
namespace Xad.Poly
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]

abbrev Series (F : Type) := Nat → F
def unit : Series F
  | 0 => 1
  | _ + 1 => 0
def plus (u v : Series F) : Series F := fun i => u i + v i
def scale (a : F) (u : Series F) : Series F := fun i => a * u i
def shift (u : Series F) : Series F
  | 0 => 0
  | i + 1 => u i
def tail (u : Series F) : Series F := fun i => u (i+1)
def linear (a : F) (u : Series F) := plus (scale a u) (shift u)

def action : List F → Series F → Series F
  | [], u => u
  | c :: cs, u => plus (scale c u) (shift (action cs u))

def product : List F → Series F
  | [] => unit
  | a :: xs => linear a (product xs)

def Bounded (n : Nat) (u : Series F) := ∀ j, n < j → u j = 0

def eval (a : F) : List F → F
  | [] => 1
  | c :: cs => c - a * eval a cs

def evaluate (a : F) : Nat → Series F → F
  | 0, u => u 0
  | n+1, u => u 0 - a * evaluate a n (tail u)

omit [Laws F] [Add F] [Mul F] [Sub F] in
theorem unit_bound : Bounded 0 (unit (F := F)) := by
  intro j hj
  cases j with
  | zero => omega
  | succ => rfl

theorem action_bound (p : List F) {n : Nat} {u : Series F} (hu : Bounded n u) :
    Bounded (n+p.length) (action p u) := by
  induction p with
  | nil => simpa [action] using hu
  | cons c cs ih =>
    intro j hj
    cases j with
    | zero => omega
    | succ k =>
      simp only [List.length_cons] at hj
      change c * u (k+1) + action cs u k = 0
      rw [hu _ (by omega), ih _ (by omega), mul_zero, add_zero]

theorem product_bound (p : List F) : Bounded p.length (product p) := by
  induction p with
  | nil => exact unit_bound
  | cons c cs ih =>
    intro j hj
    cases j with
    | zero => omega
    | succ k =>
      simp only [List.length_cons] at hj
      change c * product cs (k+1) + product cs k = 0
      rw [ih _ (by omega), ih _ (by omega), mul_zero, add_zero]

theorem scale_eval (a c : F) (n : Nat) (u : Series F) :
    evaluate a n (scale c u) = c * evaluate a n u := by
  induction n generalizing u with
  | zero => rfl
  | succ n ih =>
    change c * u 0 - a * evaluate a n (scale c (tail u)) = c * (u 0 - a * evaluate a n (tail u))
    rw [ih, mul_sub, mul_front a c]

theorem evaluate_plus (a : F) (n : Nat) (u v : Series F) :
    evaluate a n (plus u v) = evaluate a n u + evaluate a n v := by
  induction n generalizing u v with
  | zero => rfl
  | succ n ih =>
    change (u 0 + v 0) - a * evaluate a n (plus (tail u) (tail v)) =
      (u 0 - a * evaluate a n (tail u)) + (v 0 - a * evaluate a n (tail v))
    rw [ih, mul_add, sum_diff]

theorem extend_eval (a : F) {n : Nat} {u : Series F} (hu : Bounded n u) :
    evaluate a (n+1) u = evaluate a n u := by
  induction n generalizing u with
  | zero =>
    change u 0 - a * u 1 = u 0
    rw [hu 1 (by decide), mul_zero, sub_zero]
  | succ n ih =>
    have ht : Bounded n (tail u) := fun j hj => hu (j+1) (by omega)
    rw [evaluate, ih ht]
    rfl

theorem extend_many (a : F) {n : Nat} {u : Series F} (hu : Bounded n u) (k : Nat) :
    evaluate a (n+k) u = evaluate a n u := by
  induction k with
  | zero => rfl
  | succ k ih =>
    have hk : Bounded (n+k) u := fun j hj => hu j (by omega)
    exact (extend_eval a hk).trans ih

theorem add_negative (x y : F) : x + (0 - y) = x - y := by
  apply eq_sub_of_add
  rw [add_assoc, sub_add, add_zero]

theorem eval_action (a : F) (p : List F) {n : Nat} {u : Series F} (hu : Bounded n u) :
    evaluate a (n + p.length) (action p u) = eval a p * evaluate a n u := by
  induction p with
  | nil => simp only [action, eval, List.length_nil, Nat.add_zero, one_mul]
  | cons c cs ih =>
    rw [action, evaluate_plus, scale_eval, extend_many a hu, eval, sub_mul, mul_assoc]
    change c * evaluate a n u + (0 - a * evaluate a (n+cs.length) (action cs u)) = _
    rw [ih, add_negative]

theorem root_eval (a : F) (xs : List F) :
    evaluate a (xs.length+1) (linear a (product xs)) = 0 := by
  rw [linear, evaluate_plus, scale_eval, extend_eval a (product_bound xs)]
  change a * evaluate a xs.length (product xs) + (0 - a * evaluate a xs.length (product xs)) = 0
  rw [add_negative, sub_self]

theorem root_side {p q : List F} {a : F} {xs : List F}
    (len : p.length + q.length = xs.length+1)
    (eq : action p (action q unit) = product (a::xs)) : eval a p = 0 ∨ eval a q = 0 := by
  have ha := eval_action a p (action_bound q unit_bound)
  rw [eq, product, eval_action a q unit_bound] at ha
  have hlen : 0 + q.length + p.length = xs.length + 1 := by omega
  rw [hlen, root_eval] at ha
  change 0 = eval a p * (eval a q * 1) at ha
  rw [mul_one] at ha
  exact mul_eq_zero ha.symm

theorem linear_injective {a : F} {u v : Series F} (eq : linear a u = linear a v) : u = v := by
  funext n
  by_cases zero : a = 0
  · have h := congrFun eq (n+1)
    simpa only [linear, plus, scale, shift, zero, zero_mul, zero_add] using h
  · induction n with
    | zero =>
      have h := congrFun eq 0
      change a * u 0 + 0 = a * v 0 + 0 at h
      exact cancel zero (add_cancel h)
    | succ n ih =>
      have h := congrFun eq (n+1)
      change a * u (n+1) + u n = a * v (n+1) + v n at h
      rw [ih] at h
      exact cancel zero (add_cancel h)

theorem action_linear (p : List F) (a : F) (u : Series F) :
    action p (linear a u) = linear a (action p u) := by
  induction p with
  | nil => rfl
  | cons c cs ih =>
    rw [action, ih, action]
    funext j
    cases j with
    | zero =>
      simp only [linear, plus, scale, shift, add_zero]
      exact mul_front _ _ _
    | succ k =>
      simp only [linear, plus, scale, shift, mul_add]
      rw [mul_front c a, add_pairs]

end Xad.Poly
