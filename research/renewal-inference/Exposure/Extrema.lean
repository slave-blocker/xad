import Exposure.Amounts

/-! Exact extrema when k independent renewals can choose any distinct
occurrences of the same ring and the prices are known. A different
threshold is allowed for each endpoint. Restrictions of different
rings, earlier spends or correlated payments need further information. -/
namespace Renewal.Exposure.Extrema
open Xad

def amount := total (fun x : Nat => x)
def least (xs : List Nat) (k p : Nat) := k*p - total (deficit p) xs
def most (xs : List Nat) (k p : Nat) := k*p + total (credit p) xs

def Possible (xs : List Nat) (k n : Nat) :=
  ∃ chosen rest, (chosen ++ rest).Perm xs ∧ chosen.length = k ∧ amount chosen = n

theorem same {xs ys : List Nat} (perm : xs.Perm ys) (f : Nat → Nat) :
    total f xs = total f ys := by
  induction perm with
  | nil => rfl
  | cons _ _ ih => rw [total_cons,total_cons,ih]
  | swap x y xs => simp only [total_cons]; omega
  | trans _ _ a b => exact a.trans b

theorem balance (p : Nat) (xs : List Nat) :
    xs.length*p + total (credit p) xs = amount xs + total (deficit p) xs := by
  induction xs with
  | nil => simp [amount]
  | cons x xs ih =>
    simp only [amount,total_cons,List.length_cons,Nat.succ_mul,credit,deficit] at *
    omega

theorem bounds {xs k n} (can : Possible xs k n) (p : Nat) :
    least xs k p ≤ n ∧ n ≤ most xs k p := by
  obtain ⟨chosen,rest,perm,rfl,rfl⟩ := can
  rw [least,most,← same perm (deficit p),← same perm (credit p),total_append,total_append]
  have := balance p chosen
  omega

def peak (xs : List Nat) := xs.foldr max 0

theorem peak_low {xs : List Nat} {n} (mem : n ∈ xs) : n ≤ peak xs := by
  induction xs with
  | nil => contradiction
  | cons a xs ih =>
    rcases List.mem_cons.mp mem with rfl | tail
    · exact Nat.le_max_left _ _
    · exact Nat.le_trans (ih tail) (Nat.le_max_right _ _)

theorem peak_high {xs : List Nat} {n} (cap : ∀ i ∈ xs, i ≤ n) : peak xs ≤ n := by
  induction xs with
  | nil => exact Nat.zero_le _
  | cons a xs ih => exact Nat.max_le.mpr ⟨cap _ (by simp),ih (fun i hi => cap i (by simp [hi]))⟩

theorem partition {xs : List Nat} {k} (size : k ≤ xs.length) :
    ∃ (a b : List Nat) (p : Nat), (a ++ b).Perm xs ∧ a.length = k ∧
      (∀ i ∈ a, i ≤ p) ∧ (∀ j ∈ b, p ≤ j) := by
  let le := fun i j : Nat => decide (i ≤ j)
  let ys := xs.mergeSort le
  have perm : ys.Perm xs := List.mergeSort_perm _ _
  have ordered : ys.Pairwise (fun i j => i ≤ j) := by
    have sorted := List.mergeSort_sorted (le := le)
      (by simp only [le,decide_eq_true_eq]; omega)
      (by intro i j h; simp [le] at h ⊢; omega) xs
    simpa only [ys,le,decide_eq_true_eq] using sorted
  let a := ys.take k
  let b := ys.drop k
  have join : a ++ b = ys := List.take_append_drop _ _
  have between := (List.pairwise_append.mp (join.symm ▸ ordered :
    (a ++ b).Pairwise (fun i j => i ≤ j))).2.2
  exact ⟨a,b,peak a,join.symm ▸ perm,by rw [show a = ys.take k from rfl,
    List.length_take,perm.length_eq,Nat.min_eq_left size],fun _ h => peak_low h,
    fun j hj => peak_high (fun i hi => between i hi j hj)⟩

theorem no_cost {f : Nat → Nat} {xs : List Nat} (zero : ∀ x ∈ xs, f x = 0) :
    total f xs = 0 := by
  induction xs with
  | nil => rfl
  | cons a xs ih => rw [total_cons,zero _ (by simp),ih (fun x hx => zero x (by simp [hx])),Nat.zero_add]

theorem tight {xs : List Nat} {k : Nat} (size : k ≤ xs.length) :
    ∃ a b, Possible xs k (least xs k a) ∧ Possible xs k (most xs k b) := by
  obtain ⟨small,rest,a,perm,len,under,above⟩ := partition size
  obtain ⟨tail,large,b,order,smallLen,le,ge⟩ := partition (Nat.sub_le xs.length k)
  have length := order.length_eq
  rw [List.length_append] at length
  have largeLen : large.length = k := by omega
  refine ⟨a,b,⟨small,rest,perm,len,?_⟩,⟨large,tail,List.perm_append_comm.trans order,largeLen,?_⟩⟩
  · have eq := balance a small
    rw [least,← same perm (deficit a),total_append,
      no_cost (f := deficit a) (fun x hx => Nat.sub_eq_zero_of_le (above x hx))]
    rw [len,no_cost (f := credit a) (fun x hx => Nat.sub_eq_zero_of_le (under x hx))] at eq
    omega
  · have eq := balance b large
    rw [most,← same order (credit b),total_append,
      no_cost (f := credit b) (fun x hx => Nat.sub_eq_zero_of_le (le x hx))]
    rw [largeLen,no_cost (f := deficit b) (fun x hx => Nat.sub_eq_zero_of_le (ge x hx))] at eq
    omega

/-- The best lower and upper thresholds are exact, even with repeated
denominations. It need not be possible to realize intermediate totals. -/
theorem min_max {xs : List Nat} {k : Nat} (size : k ≤ xs.length) :
    ∃ a b, Possible xs k (least xs k a) ∧ Possible xs k (most xs k b) ∧
    (∀ n, Possible xs k n → least xs k a ≤ n ∧ n ≤ most xs k b) ∧
    ∀ p, least xs k p ≤ least xs k a ∧ most xs k b ≤ most xs k p := by
  obtain ⟨a,b,lo,hi⟩ := tight size
  exact ⟨a,b,lo,hi,fun _ n => ⟨(bounds n a).1,(bounds n b).2⟩,
    fun p => ⟨(bounds lo p).1,(bounds hi p).2⟩⟩

end Renewal.Exposure.Extrema
