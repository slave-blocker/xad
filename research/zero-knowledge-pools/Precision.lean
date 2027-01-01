import Xad.Arithmetic

/-! Privacy and availability for two sequential, independently submitted
renewals. Each possible first debit leaves a number of valid next sizes.
For a common public label a safe test can accept at most the smallest
number in that class. Distinct possibilities are counted once. -/
namespace ZeroPools.Precision
open Xad

def triangle : Nat → Nat
  | 0 => 0
  | n+1 => triangle n + n

structure Class where
  allowed : Nat
  counts : List Nat

def ordered : Nat → List Nat → Prop
  | _, [] => True
  | floor, x :: xs => floor ≤ x ∧ ordered (x+1) xs

def Class.safe (c : Class) := ordered c.allowed c.counts
def Class.size (c : Class) := c.counts.length
def Class.denied (c : Class) := total (fun x => x - c.allowed) c.counts

variable {xs : List Nat} {a b k n q t r : Nat} {groups : List Class}

theorem weaken (h : ordered b xs) (le : a ≤ b) : ordered a xs := by
  cases xs with
  | nil => trivial
  | cons _ _ => exact ⟨Nat.le_trans le h.1,h.2⟩

theorem gaps (xs : List Nat) (a t : Nat) (h : ordered (a+t) xs) :
    triangle xs.length + xs.length * t ≤ total (fun x => x-a) xs := by
  induction xs generalizing t with
  | nil => simp [triangle]
  | cons x xs ih =>
    obtain ⟨lo,tail⟩ := h
    have := ih (t+1) (weaken tail (by omega))
    simp only [total_cons, List.length_cons, triangle, Nat.succ_mul, Nat.mul_succ] at *
    omega

theorem one_class {c : Class} (h : c.safe) : triangle c.size ≤ c.denied := by
  simpa only [Class.size,Class.denied,Nat.add_zero,Nat.mul_zero] using
    gaps c.counts c.allowed 0 h

theorem later (q b : Nat) : triangle q + b*q ≤ triangle (q+b) := by
  induction b with
  | zero => simp
  | succ b ih =>
    rw [Nat.succ_mul]
    change triangle q + (b*q + q) ≤ triangle (q+b) + (q+b)
    omega

theorem earlier (k b : Nat) : triangle (k+b) ≤ triangle k + b*(k+b) := by
  induction b with
  | zero => simp
  | succ b ih =>
    rw [Nat.add_succ, triangle, Nat.succ_mul, Nat.mul_succ]
    omega

theorem tangent (q k : Nat) : triangle q + k*q ≤ triangle k + q*q := by
  rcases Nat.le_total q k with le | le
  · obtain ⟨b,rfl⟩ := Nat.exists_eq_add_of_le le
    rw [Nat.add_mul]
    have := later q b
    omega
  · obtain ⟨b,rfl⟩ := Nat.exists_eq_add_of_le le
    rw [Nat.add_mul k b (k+b)]
    have := earlier k b
    omega

theorem sum_cost (safe : ∀ c ∈ groups, Class.safe c) (q : Nat) :
    groups.length * triangle q + total Class.size groups * q ≤
      total Class.denied groups + groups.length * (q*q) := by
  induction groups with
  | nil => simp
  | cons c cs ih =>
    have head := one_class (safe c (by simp))
    have step := tangent q c.size
    have tail := ih (fun x h => safe x (by simp [h]))
    simp only [List.length_cons,total_cons,Nat.succ_mul,Nat.add_mul]
    omega

/-- For t possible labels and n = tq+r distinct remaining-room counts
this is a lower bound on false negative ordered pairs. -/
theorem minimum (safe : ∀ c ∈ groups, Class.safe c) (labels : groups.length = t)
    (counts : total Class.size groups = t*q + r) :
    t * triangle q + r*q ≤ total Class.denied groups := by
  have h := sum_cost safe q
  rw [labels,counts,Nat.add_mul,Nat.mul_assoc t q q] at h
  omega

def classes : Nat → List Nat → List Class
  | _, [] => []
  | start, k :: ks => ⟨start, List.range' start k⟩ :: classes (start+k) ks

def flatten : List Class → List Nat
  | [] => []
  | c :: cs => c.counts ++ flatten cs

theorem line (start n : Nat) :
    ordered start (List.range' start n) ∧ (List.range' start n).length = n := by
  induction n generalizing start with
  | zero => exact ⟨trivial,rfl⟩
  | succ k ih =>
    have := ih (start+1)
    exact ⟨⟨Nat.le_refl _,this.1⟩,congrArg Nat.succ this.2⟩

theorem line_cost (a t n : Nat) :
    total (fun x => x-a) (List.range' (a+t) n) = triangle n + n*t := by
  induction n generalizing t with
  | zero => simp [List.range', triangle]
  | succ n ih =>
    rw [List.range', total_cons, Nat.add_assoc, ih (t+1), triangle, Nat.succ_mul, Nat.mul_succ]
    omega

theorem join (start k n : Nat) :
    List.range' start k ++ List.range' (start+k) n = List.range' start (k+n) := by
  induction k generalizing start with
  | zero => simp [List.range']
  | succ k ih =>
    rw [List.range',List.cons_append,show start + (k+1) = start+1+k by omega,
      ih (start+1),Nat.succ_add,List.range']

theorem construction (start : Nat) (sizes : List Nat) :
    (∀ c ∈ classes start sizes, Class.safe c) ∧
    flatten (classes start sizes) = List.range' start (total id sizes) ∧
    (classes start sizes).length = sizes.length ∧
    total Class.size (classes start sizes) = total id sizes ∧
    total Class.denied (classes start sizes) = total triangle sizes := by
  induction sizes generalizing start with
  | nil => simp [classes,flatten,List.range',total]
  | cons k ks ih =>
    obtain ⟨valid,order,labels,count,cost⟩ := ih (start+k)
    have info := line start k
    have paid : total (fun x => x-start) (List.range' start k) = triangle k := by
      simpa using line_cost start 0 k
    rw [classes]
    refine ⟨?_,?_,?_,?_,?_⟩
    · intro c mem
      rcases List.mem_cons.mp mem with rfl | tail
      · exact info.1
      · exact valid c tail
    · rw [flatten,order,total_cons]
      exact join start k _
    · simp [labels]
    · rw [total_cons,count,total_cons]
      exact congrArg (· + total id ks) info.2
    · rw [total_cons,cost,total_cons]
      exact congrArg (· + total triangle ks) paid

theorem repeated (f : Nat → Nat) (n k : Nat) :
    total f (List.replicate n k) = n * f k := by
  induction n with
  | zero => simp
  | succ n ih =>
    rw [List.replicate_succ, total_cons, ih, Nat.succ_mul, Nat.add_comm]

/-- Attainment by contiguous classes of widths q or q+1. The flattened
list is exactly the required range, including the zero-demand class. -/
theorem attainable (t q r : Nat) (le : r ≤ t) :
    ∃ groups : List Class,
      (∀ c ∈ groups, Class.safe c) ∧ flatten groups = List.range' 0 (t*q+r) ∧
      groups.length = t ∧ total Class.size groups = t*q+r ∧
      total Class.denied groups = t * triangle q + r*q := by
  let sizes := List.replicate (t-r) q ++ List.replicate r (q+1)
  have length : sizes.length = t := by
    simp only [sizes,List.length_append,List.length_replicate]
    omega
  have cover : total id sizes = t*q + r := by
    rw [show sizes = _ ++ _ from rfl, total_append,repeated,repeated]
    simp only [id, Nat.mul_succ]
    have eq := Nat.add_mul (t-r) r q
    rw [Nat.sub_add_cancel le] at eq
    omega
  have denied : total triangle sizes = t * triangle q + r*q := by
    rw [show sizes = _ ++ _ from rfl, total_append,repeated,repeated,triangle,Nat.mul_add]
    have eq := Nat.add_mul (t-r) r (triangle q)
    rw [Nat.sub_add_cancel le] at eq
    omega
  refine ⟨classes 0 sizes,?_⟩
  have := construction 0 sizes
  rwa [length,cover,denied] at this

end ZeroPools.Precision
