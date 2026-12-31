import Std

/-! Exact sum of rounded prices on a consecutive interval of receipt
values. The executable algorithm follows quotient/remainder recursion.
The specification enumerates values, the checker does not. -/
namespace Renewal.Floor

def sum : Nat → (Nat → Nat) → Nat
  | 0, _ => 0
  | n+1, f => sum n f + f n

theorem same {f g : Nat → Nat} {n} (eq : ∀ i < n, f i = g i) :
    sum n f = sum n g := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [sum,sum,ih (fun i h => eq i (by omega)),eq n (by omega)]

theorem add (n : Nat) (f g : Nat → Nat) :
    sum n (fun i => f i + g i) = sum n f + sum n g := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,ih,sum.eq_2 f n,sum.eq_2 g n]; omega

theorem zeros (n : Nat) : sum n (fun _ => 0) = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,ih]

theorem swap (n k : Nat) (f : Nat → Nat → Nat) :
    sum n (fun i => sum k (f i)) = sum k (fun j => sum n (fun i => f i j)) := by
  induction n with
  | zero => exact (zeros k).symm
  | succ n ih =>
    rw [sum,ih]
    simp only [sum]
    exact (add k _ _).symm

theorem first (n : Nat) (f : Nat → Nat) :
    sum (n+1) f = f 0 + sum n (fun i => f (i+1)) := by
  induction n with
  | zero => simp [sum]
  | succ n ih =>
    rw [sum,ih,sum.eq_2 _ n]
    omega

theorem count (n k : Nat) :
    sum n (fun i => if n-i ≤ k then 1 else 0) = min k n := by
  induction n with
  | zero => simp [sum]
  | succ n ih =>
    rw [first]
    simp only [Nat.succ_sub_succ_eq_sub,Nat.sub_zero,ih]
    split <;> omega

theorem count_div {n x m : Nat} (pos : 0 < m) (room : x/m ≤ n) :
    sum n (fun i => if (n-i)*m ≤ x then 1 else 0) = x/m := by
  simp only [← Nat.le_div_iff_mul_le pos,count,Nat.min_eq_left room]

/-- The arithmetic specification. -/
def slow (n m a b : Nat) := sum n (fun i => (i*a + b) / m)

/-- Rows count rectangles under the line. Reverse the order of the
columns so their heights again increase with the index. -/
theorem transpose {m a b : Nat} (n : Nat) (ma : 0 < m) (aa : 0 < a) (bb : b < m) :
    slow n m a b = slow ((n*a+b)/m) a m ((n*a+b)%m) := by
  let k := (n*a + b) / m
  let r := (n*a + b) % m
  have qr : k*m + r = n*a+b := by rw [Nat.mul_comm k]; exact Nat.div_add_mod _ _
  let cells := fun i j : Nat => if (k-j)*m ≤ i*a+b then 1 else 0
  have rows : slow n m a b = sum n (fun i => sum k (cells i)) := by
    apply same
    intro i hi
    have le := Nat.mul_le_mul_right a (Nat.le_of_lt hi)
    have bound : (i*a+b)/m ≤ k := by
      dsimp only [k]
      exact (Nat.le_div_iff_mul_le ma).mpr
        (Nat.le_trans (Nat.div_mul_le_self _ m) (Nat.add_le_add_right le b))
    exact (count_div ma bound).symm
  rw [rows,swap]
  apply same
  intro j hj
  have less := Nat.mul_le_mul_right m (show j+1 ≤ k by omega)
  rw [Nat.succ_mul] at less
  have bound : (j*m+r)/a ≤ n :=
    Nat.le_of_lt ((Nat.div_lt_iff_lt_mul aa).mpr (by omega))
  change sum n (fun i => cells i j) = (j*m+r)/a
  rw [← count_div aa bound]
  apply same
  intro i hi
  have m1 : (k-j)*m+j*m = k*m := by
    rw [← Nat.add_mul,Nat.sub_add_cancel (by omega)]
  have m2 : (n-i)*a+i*a = n*a := by
    rw [← Nat.add_mul,Nat.sub_add_cancel (by omega)]
  have iff : (k-j)*m ≤ i*a+b ↔ (n-i)*a ≤ j*m+r := by omega
  simp only [cells,iff]

def tri (n : Nat) := (n-1)*n/2

theorem tri_step (n : Nat) : tri (n+1) = tri n + n := by
  cases n with
  | zero => decide
  | succ k =>
    unfold tri
    simp only [Nat.add_sub_cancel]
    have eq : (k+1)*(k+1+1) = k*(k+1) + 2*(k+1) := by
      rw [Nat.mul_succ,Nat.succ_mul k (k+1)]
      omega
    rw [eq,Nat.add_mul_div_left _ _ (by decide : 0 < 2)]

theorem divide_entry (i a b : Nat) {m : Nat} (pos : m > 0) :
    (i*a + b)/m = i*(a/m) + b/m + (i*(a%m) + b%m)/m := by
  have eq : i*a + b = m*(i*(a/m)+b/m) + (i*(a%m) + b%m) := by
    rw [Nat.mul_add,Nat.mul_left_comm m i,Nat.add_add_add_comm,
        ← Nat.mul_add,Nat.div_add_mod,Nat.div_add_mod]
  rw [eq,Nat.mul_add_div pos]

theorem peel (n a b : Nat) {m : Nat} (pos : m > 0) :
    slow n m a b = tri n*(a/m) + n*(b/m) + slow n m (a%m) (b%m) := by
  induction n with
  | zero => simp [slow,tri,sum]
  | succ n ih =>
    unfold slow at *
    rw [sum.eq_2 _ n,sum.eq_2 _ n,ih,divide_entry n a b pos,tri_step,Nat.add_mul,Nat.succ_mul]
    omega

theorem base_case {m b : Nat} (bb : b < m) (n : Nat) : slow n m 0 b = 0 := by
  simp only [slow,Nat.mul_zero,Nat.zero_add,Nat.div_eq_of_lt bb,zeros]

def fast (n m a b : Nat) : Nat :=
  if _hm : m = 0 then 0 else
    let x := a % m
    let y := n*x + b%m
    tri n * (a/m) + n * (b/m) +
      if x = 0 then 0 else fast (y/m) x m (y%m)
termination_by m
decreasing_by exact Nat.mod_lt _ (Nat.pos_of_ne_zero _hm)

theorem fast_correct (n m a b : Nat) : fast n m a b = slow n m a b := by
  induction m using Nat.strongRecOn generalizing n a b with
  | ind m ih =>
    rw [fast]
    split
    · next eq =>
      subst m
      simp only [slow,Nat.div_zero,zeros]
    · next nonzero =>
      have pos := Nat.pos_of_ne_zero nonzero
      have bb := Nat.mod_lt b pos
      simp only
      rw [peel n a b pos]
      split
      · next hz => rw [hz,base_case bb]
      · next nz =>
        rw [ih _ (Nat.mod_lt a pos),transpose n pos (Nat.pos_of_ne_zero nz) bb]

end Renewal.Floor
