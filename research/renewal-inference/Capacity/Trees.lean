import Capacity.Branching

/-! Sharp bounds for finite binary splits with no larger decoy or other
widening. Each child inherits a common upper bound after the fee.
All leaves must have enough value for an unreduced solo renewal. -/
namespace Renewal.Capacity.Branching
open Xad

inductive Tree where
  | leaf
  | fork (left right : Tree)
  deriving Repr, DecidableEq

namespace Tree

def leaves : Tree → Nat
  | .leaf => 1
  | .fork l r => l.leaves + r.leaves

/-- External path length, the sum of depths of all leaves. -/
def depthSum : Tree → Nat
  | .leaf => 0
  | .fork l r => l.depthSum + r.depthSum + (l.leaves + r.leaves)

theorem leaves_positive (t : Tree) : 0 < t.leaves := by
  induction t with
  | leaf => decide
  | fork _ _ l r => rw [leaves]; omega

theorem power_floor (k : Nat) : k+1 ≤ 2^k := by
  induction k with
  | zero => decide
  | succ k ih => rw [Nat.pow_succ]; omega

/-- A lower bound on total depth for every k. Taking the integer
logarithm of the number of leaves plus one gives a sharp bound. -/
theorem depth_floor (t : Tree) (k : Nat) :
    (k+1) * t.leaves ≤ t.depthSum + 2^k := by
  induction t generalizing k with
  | leaf => simpa [leaves,depthSum] using power_floor k
  | fork l r left right =>
    cases k with
    | zero => simp [leaves,depthSum]; omega
    | succ k =>
      have a := left k
      have b := right k
      rw [leaves,depthSum,Nat.succ_mul,Nat.mul_add,Nat.pow_succ]
      omega

/-- Split e of the 2^k leaves once more, from left to right. -/
def complete : Nat → Nat → Tree
  | 0, e => if e = 0 then .leaf else .fork .leaf .leaf
  | k+1, e => .fork (complete k (min e (2^k))) (complete k (e-2^k))

theorem complete_size (k e : Nat) (room : e ≤ 2^k) :
    (complete k e).leaves = 2^k + e ∧
    (complete k e).depthSum + 2^(k+1) = (k+2) * (complete k e).leaves := by
  induction k generalizing e with
  | zero =>
    have : e = 0 ∨ e = 1 := by simp at room; omega
    rcases this with rfl | rfl <;> decide
  | succ k ih =>
    rw [Nat.pow_succ] at room
    obtain ⟨len₁,dep₁⟩ := ih (min e (2^k)) (Nat.min_le_right _ _)
    obtain ⟨len₂,dep₂⟩ := ih (e-2^k) (by omega)
    rw [complete,leaves,depthSum]
    constructor
    · rw [Nat.pow_succ]
      omega
    · rw [Nat.pow_succ 2 (k+1),Nat.succ_mul,Nat.mul_add]
      omega

def balanced (n : Nat) := complete n.log2 (n - 2^n.log2)

theorem balanced_optimal {n : Nat} (positive : 0 < n) :
    (balanced n).leaves = n ∧
    (balanced n).depthSum + 2^(n.log2+1) = (n.log2+2) * n ∧
    ∀ t : Tree, t.leaves = n → (balanced n).depthSum ≤ t.depthSum := by
  have lower := Nat.log2_self_le (Nat.ne_of_gt positive)
  have upper := Nat.lt_log2_self (n := n)
  rw [Nat.pow_succ] at upper
  obtain ⟨count,depth⟩ := complete_size n.log2 (n-2^n.log2) (by omega)
  change (balanced n).leaves = _ at count
  rw [Nat.add_sub_of_le lower] at count
  change (balanced n).depthSum + _ = _ * (balanced n).leaves at depth
  rw [count] at depth
  refine ⟨count,depth,?_⟩
  intro t size
  have best := depth_floor t (n.log2+1)
  rw [size] at best
  exact Nat.le_of_add_le_add_right (Nat.le_trans (Nat.le_of_eq depth) best)

/-- A covered root, positive fees, exact transfers, no widening, and
at least three atoms left at every terminal position. -/
inductive Plan : Tree → Nat → Nat → List Claim → Prop
  | tip {a u} (ready : 3 ≤ a) (covered : a ≤ u) (cap : u ≤ capacity) :
      Plan .leaf a u [⟨a,u⟩]
  | split {l r : Tree} {a u x y fee next : Nat} {xs ys : List Claim}
      (covered : a ≤ u) (cap : u ≤ capacity) (positive : 1 ≤ fee)
      (balance : a = x + y + fee) (joint : x+y ≤ next) (narrow : next+fee ≤ u)
      (left : Plan l x next xs) (right : Plan r y next ys) :
      Plan (.fork l r) a u (xs ++ ys)

variable {t : Tree} {a u : Nat} {ys : List Claim}

theorem plan_size (p : Plan t a u ys) :
    ys.length = t.leaves ∧ (∀ y ∈ ys, 3 ≤ y.atoms) ∧ Covered ys := by
  induction p with
  | tip ready covered cap =>
    simp [leaves,Covered,ready,covered,cap]
  | split _ _ _ _ _ _ _ _ left right =>
    simp only [leaves,List.length_append,left.1,right.1,Covered,List.forall_mem_append]
    exact ⟨True.intro,⟨left.2.1,right.2.1⟩,left.2.2,right.2.2⟩

theorem plan_history (p : Plan t a u ys) :
    ∃ f, History [⟨a,u⟩] ys f ∧ f.wider = 0 ∧ t.leaves ≤ f.fees+1 := by
  induction p with
  | tip => exact ⟨_,.idle _,rfl,by decide⟩
  | @split l r a u x y fee next xs ys _ cap pos eq joint narrow _ _ left right =>
    obtain ⟨fx,paidX,wx,lx⟩ := left
    obtain ⟨fy,paidY,wy,ly⟩ := right
    let pay : Transfer := ⟨[⟨a,u⟩],[x,y],fee,next⟩
    have funded : pay.Funded := by
      refine ⟨Or.inl rfl,Or.inr rfl,pos,?_,?_,show next ≤ capacity by omega⟩
      · simpa [pay,money] using eq
      · simpa [pay] using joint
    have single : History [⟨a,u⟩] [⟨x,next⟩,⟨y,next⟩] pay.flow :=
      .pay (rest := []) funded (.refl _) (.refl _)
    refine ⟨_,single.follow (paidX.beside paidY),?_,?_⟩
    · simp [Flow.plus,Transfer.flow,pay,limits,wx,wy,Nat.sub_eq_zero_of_le narrow]
    · simp only [leaves,Flow.plus,Transfer.flow,pay]
      omega

/-- Each unit of depth costs at least one unit of inherited limit. -/
theorem plan_upper (p : Plan t a u ys) :
    limits ys + t.depthSum ≤ t.leaves * u := by
  induction p with
  | tip => simp [limits,depthSum,leaves]
  | @split l r a u x y fee next xs ys _ _ pos _ _ narrow _ _ left right =>
    have step : next+1 ≤ u := by omega
    have top := Nat.mul_le_mul_left (l.leaves + r.leaves) step
    rw [Nat.mul_add,Nat.mul_one,Nat.add_mul] at top
    simp only [limits,total_append,depthSum,leaves] at *
    omega

/-- Construct the amounts as well as the shape. Give the left subtree
its minimum funding and all remaining surplus to the right subtree. -/
theorem realize (t : Tree) (funds : 4*t.leaves ≤ a+1)
    (covered : a ≤ u) (cap : u ≤ capacity) :
    ∃ ys, Plan t a u ys ∧ money ys + t.leaves = a + 1 ∧
      limits ys + t.depthSum = t.leaves * u := by
  induction t generalizing a u with
  | leaf =>
    rw [leaves] at funds
    exact ⟨_,.tip (by omega) covered cap,by simp [money,leaves],by simp [limits,leaves,depthSum]⟩
  | fork l r left right =>
    rw [leaves] at funds
    have lpos := l.leaves_positive
    have rpos := r.leaves_positive
    let x := 4*l.leaves - 1
    let y := a - 4*l.leaves
    have split : a = x + y + 1 := by simp only [x,y]; omega
    have one : u - 1 + 1 = u := by omega
    obtain ⟨xs,px,mx,bx⟩ := left (a := x) (u := u - 1) (by simp only [x]; omega)
      (by omega) (by omega)
    obtain ⟨ys,py,my,by'⟩ := right (a := y) (u := u - 1) (by simp only [y]; omega)
      (by omega) (by omega)
    refine ⟨_,.split covered cap (Nat.le_refl 1) split (by omega) (Nat.le_of_eq one) px py,?_,?_⟩
    · simp only [money,total_append,leaves] at *
      omega
    · have eq : (l.leaves + r.leaves)*u =
          l.leaves*(u-1)+r.leaves*(u-1)+(l.leaves+r.leaves) := by
        calc
          _ = (l.leaves+r.leaves)*(u-1+1) := by rw [one]
          _ = _ := by rw [Nat.mul_add,Nat.add_mul,Nat.mul_one]
      simp only [limits,total_append,leaves,depthSum] at *
      omega

def maximum (n u : Nat) :=
  n*u - ((n.log2+2)*n - 2^(n.log2+1))

theorem sharp_upper (p : Plan t a u ys) :
    limits ys ≤ maximum ys.length u := by
  have bound := plan_upper p
  have ⟨_,depth,best⟩ := balanced_optimal t.leaves_positive
  have := best t rfl
  rw [(plan_size p).1,maximum]
  omega

theorem sharp_attained {n : Nat} (positive : 0 < n) (funds : 4*n ≤ a+1)
    (covered : a ≤ u) (cap : u ≤ capacity) :
    ∃ ys, Plan (balanced n) a u ys ∧ ys.length = n ∧ money ys + n = a+1 ∧
      limits ys = maximum n u := by
  obtain ⟨size,depth,_⟩ := balanced_optimal positive
  have enough : 4*(balanced n).leaves ≤ a+1 := by rwa [size]
  obtain ⟨ys,plan,m,b⟩ := realize (balanced n) enough covered cap
  rw [size] at m b
  refine ⟨ys,plan,(plan_size plan).1.trans size,m,?_⟩
  unfold maximum
  omega

/-- Equality in the sharp construction requires only minimum ordinary
fees. The sum of excess above real value arises entirely from copying
the group limit at splits. -/
theorem sharp_history {n : Nat} (positive : 0 < n) (funds : 4*n ≤ a+1)
    (covered : a ≤ u) (cap : u ≤ capacity) :
    ∃ ys f, Plan (balanced n) a u ys ∧ History [⟨a,u⟩] ys f ∧
      ys.length = n ∧ money ys + n = a+1 ∧ limits ys = maximum n u ∧
      f.fees + 1 = n ∧ f.wider = 0 := by
  obtain ⟨ys,plan,len,m,b⟩ := sharp_attained positive funds covered cap
  obtain ⟨f,run,wide,_⟩ := plan_history plan
  have h := (history_totals run).1
  have eq : money [⟨a,u⟩] = a := by simp [money]
  exact ⟨ys,f,plan,run,len,m,b,by omega,wide⟩

end Tree
end Renewal.Capacity.Branching
