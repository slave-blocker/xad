import ReplaySets

/-! Exact maximum gross across distinct solo inputs with the same candidate
ring of g positive sibling pairs. All pairs have total S, equal fee f,
and use the previous seal's gross G. No public split or signer is needed. -/
namespace ZeroPools.Groups
open Xad Renewal.Capacity

structure Terms where
  net : Nat
  fee : Nat
  gross : Nat
  deriving Repr

def one (t : Terms) (a : Nat) :=
  ∃ x, 0 < x ∧ x < t.net ∧ a = cutAmount t.gross x ∧ t.fee < a

def two (t : Terms) (a : Nat) :=
  ∃ x y, one t x ∧ one t y ∧ a = x + y ∧
    ∃ r s, 0 < r ∧ 0 < s ∧ r+s = t.net ∧
      cutAmount t.gross r = x ∧ cutAmount t.gross s = y

/-- Count a pair once, whether zero, one or both slots were selected. -/
inductive Possible (t : Terms) : Nat → Nat → Nat → Prop
  | start : Possible t 0 0 0
  | skip {g k a} : Possible t g k a → Possible t (g+1) k a
  | single {g k a x} : Possible t g k a → one t x → Possible t (g+1) (k+1) (a+x)
  | both {g k a z} : Possible t g k a → two t z → Possible t (g+1) (k+2) (a+z)

def Peak (p : Nat → Prop) (n : Nat) := p n ∧ ∀ x, p x → x ≤ n

/-- k ≤ g singles, otherwise 2g-k singles and k-g doubles. -/
def bound (g k u v : Nat) :=
  if k ≤ g then k*u else (2*g-k)*u + (k-g)*v

variable {t : Terms} {g k a u v : Nat}

theorem count (h : Possible t g k a) : 3 ≤ t.fee+1 →
    3*k ≤ a := by
  induction h with
  | start => simp
  | skip _ ih => exact ih
  | single _ hx ih =>
    obtain ⟨_,_,_,_,fee⟩ := hx
    intro h; have := ih h; omega
  | both _ hz ih =>
    obtain ⟨_,_,⟨_,_,_,_,f⟩,⟨_,_,_,_,j⟩,_,_⟩ := hz
    intro h; have := ih h; omega

theorem limits (h : Possible t g k a) (single : Peak (one t) u)
    (pair : Peak (two t) v) :
    k ≤ 2*g ∧ a ≤ k*u ∧ a + g*v + k*u ≤ 2*g*u + k*v := by
  have pairLimit : v ≤ 2*u := by
    obtain ⟨x,y,hx,hy,sum,_⟩ := pair.1
    have := single.2 _ hx
    have := single.2 _ hy
    omega
  induction h with
  | start => simp
  | skip _ ih =>
    simp only [Nat.add_mul,Nat.mul_add,Nat.mul_one,Nat.one_mul]
    omega
  | single _ hx ih =>
    have := single.2 _ hx
    simp only [Nat.add_mul,Nat.mul_add,Nat.mul_one,Nat.one_mul]
    omega
  | both _ hz ih =>
    have := pair.2 _ hz
    simp only [Nat.add_mul,Nat.mul_add,Nat.mul_one,Nat.one_mul]
    omega

theorem upper (h : Possible t g k a) (single : Peak (one t) u)
    (pair : Peak (two t) v) : a ≤ bound g k u v := by
  obtain ⟨_,basic,strong⟩ := limits h single pair
  unfold bound
  split
  · exact basic
  · rw [Nat.mul_sub_right_distrib,Nat.mul_sub_right_distrib]
    omega

theorem realize (single : one t u) (pair : two t v) (s b empty : Nat) :
    Possible t (s+b+empty) (s+2*b) (s*u+b*v) := by
  induction empty with
  | succ _ ih => exact .skip ih
  | zero =>
    simp only [Nat.add_zero]
    induction b with
    | succ b ih =>
      rw [Nat.mul_succ 2 b,Nat.succ_mul b v,← Nat.add_assoc s (2*b),
        ← Nat.add_assoc (s*u)]
      exact .both ih pair
    | zero =>
      simp only [Nat.mul_zero,Nat.zero_mul,Nat.add_zero]
      induction s with
      | zero => rw [Nat.zero_mul]; exact .start
      | succ _ ih => rw [Nat.succ_mul]; exact .single ih single

theorem sharp (size : k ≤ 2*g) (single : Peak (one t) u) (pair : Peak (two t) v) :
    Peak (Possible t g k) (bound g k u v) := by
  refine ⟨?_,fun _ h => upper h single pair⟩
  unfold bound
  split
  · have h := realize single.1 pair.1 k 0 (g-k)
    simpa only [Nat.zero_mul,Nat.mul_zero,Nat.add_zero,show k+(g-k)=g by omega] using h
  · have h := realize single.1 pair.1 (2*g-k) (k-g) 0
    rwa [show 2*g-k+(k-g)+0=g by omega,show 2*g-k+2*(k-g)=k by omega] at h

theorem normal (enough : 2*(t.fee+1) ≤ t.net) (plain : t.gross ≤ retainedLimit) :
    Peak (one t) (t.net-1) ∧ Peak (two t) t.net := by
  simp only [Peak,one,two,cutAmount,if_pos plain]
  refine ⟨⟨⟨t.net-1,by omega⟩,?_⟩,⟨?_,?_⟩⟩
  · rintro a ⟨x,h⟩; omega
  · refine ⟨t.fee+1,t.net-(t.fee+1),⟨t.fee+1,by omega⟩,
      ⟨t.net-(t.fee+1),by omega⟩,by omega,t.fee+1,t.net-(t.fee+1),by omega⟩
  · rintro a ⟨_,_,_,_,_,_,_,h⟩; omega

/-- Equivalence, including maturity and the retained limit for a fixed
candidate. The actual price is used in each possible interpretation. -/
theorem robust_gate (c : Context) (size : k ≤ 2*g) (positive : 0 < k)
    (fee : 2 ≤ t.fee) (single : Peak (one t) u) (pair : Peak (two t) v) :
    (∀ a, Possible t g k a → c.fits a) ↔ bound g k u v ≤ c.room := by
  have best := sharp size single pair
  have pos : ∀ a, Possible t g k a → 0 < a := by
    intro a h
    have := count h (by omega)
    omega
  constructor
  · intro all
    exact (positive_gate (pos _ best.1)).mp (all _ best.1)
  · intro ok a h
    exact (positive_gate (pos a h)).mpr (Nat.le_trans (best.2 _ h) ok)

def terms : Terms := ⟨16499,2,0⟩
def closing : Context :=
  ⟨102444855,0,some 102444855,retainedLimit-264000-131992,2*period,0,true⟩

theorem improvement :
    (∀ a, Possible terms 8 15 a → closing.fits a) ∧
    Peak (Possible terms 8 15) 131991 ∧
    ¬closing.fits (15*16499) ∧ ¬closing.fits (15*16498) ∧
    closing.room = 131992 := by
  obtain ⟨single,pair⟩ := normal (t := terms) (by decide) (by decide)
  refine ⟨(robust_gate closing (g := 8) (k := 15) (by decide) (by decide)
    (by decide) single pair).mpr (by decide),sharp (by decide) single pair,?_,?_,by decide⟩
  all_goals rw [positive_gate (by decide)]; decide

/-- All 16,496 distinct totals in this subfamily fit at the same time
in the sense of universal approval, not simultaneous redemption. -/
theorem variation (x : Nat) (lo : 3 ≤ x) (hi : x ≤ 16498) :
    Possible terms 8 15 (x+115493) ∧ closing.fits (x+115493) := by
  have possible : one terms x := ⟨x,by omega,show x < 16499 by omega,by simp [terms,cutAmount],lo⟩
  have pair := (normal (t := terms) (by decide) (by decide)).2.1
  have h := realize possible pair 1 7 0
  rw [Nat.one_mul] at h
  exact ⟨h,improvement.1 _ h⟩

def parent : Pools := ⟨2*period-1,closing.prior,closing.carry⟩
def report : Notice := ⟨2*period,30,264030,0,0⟩


theorem close_rule (p : Pools) (n : Notice) (d : Nat)
    (time : n.height = nextHeight p.tip) (cut : n.height % period = 0)
    (payout : n.miner = subsidy n.height + n.fees) (award : n.prover = 0)
    (loss : n.loss = 0) (fees : n.fees ≤ p.current)
    (limit : p.stock + miningReserve p.tip ≤ capacity)
    (reserve : retainedLimit + miningReserve n.height ≤ capacity)
    (prior : d ≤ p.prior)
    (room : p.current + d + subsidy n.height ≤ retainedLimit) :
    good p n 0 d ∧ expiry p (build p n d) + d = p.prior ∧
    (finish p (build p n d)).stock = p.current + d + subsidy n.height := by
  have eq : (build p n d).seal := cut
  have step : (finish p (build p n d)).stock = p.current + d + subsidy n.height := by
    rw [finish,if_pos eq]
    simp only [Pools.stock,Nat.add_zero,build,award,Nat.min_eq_left room]
  refine ⟨⟨?_,payout,?_⟩,?_,step⟩
  · unfold Monetary
    rw [step]
    simp only [Master.issue,build,award,Nat.add_zero,true_or,true_and]
    omega
  · rw [reduction,if_pos eq]
    simp only [build,award,Nat.add_zero,loss,Nat.sub_eq_zero_of_le room]
  · rw [expiry,if_pos eq]
    exact Nat.sub_add_cancel prior

theorem all_close (h : Possible terms 8 15 a) :
    good parent report 0 a ∧
    expiry parent (build parent report a) + a = parent.prior ∧
    (finish parent (build parent report a)).stock =
      parent.current + a + subsidy report.height := by
  have peak := improvement.2.1.2 a h
  apply close_rule <;> try decide
  · exact Nat.le_trans peak (by decide)
  · exact Nat.le_trans (Nat.add_le_add_right (Nat.add_le_add_left peak _) _) (by decide)

end ZeroPools.Groups

namespace ZeroPools.Groups
open Xad Renewal.Capacity

/-- At the end of a tail period, the entire pre-expiry stock is two tail
periods of subsidies. Only a small old balance remains after earlier imports. -/
def smallTerms : Terms := ⟨374,2,0⟩
def smallRoom : Context :=
  ⟨2992,0,some 2992,2*period*6000-2992-6000,4*period,0,true⟩

theorem far_from_cut :
    (∀ a, Possible smallTerms 8 15 a → smallRoom.fits a) ∧
    Peak (Possible smallTerms 8 15) 2991 ∧ ¬smallRoom.fits (15*374) ∧
    smallRoom.carry + 6000 + 15*374 < retainedLimit ∧
    smallRoom.prior + smallRoom.carry + 6000 = 4147200000 := by
  obtain ⟨single,pair⟩ := normal (t := smallTerms) (by decide) (by decide)
  refine ⟨(robust_gate smallRoom (g := 8) (k := 15) (by decide) (by decide)
    (by decide) single pair).mpr (by decide),sharp (by decide) single pair,?_,by decide⟩
  rw [positive_gate (by decide)]
  decide

/-- Minimal cumulative public charge for every prefix when each new
solo has a minimum independent charge m. No regrouping earlier debits. -/
def schedule (g k u v m : Nat) :=
  if k ≤ g then k*u else g*u + (k-g)*max m (v-u)

theorem majorant {g k u v m : Nat} (size : k ≤ 2*g) :
    bound g k u v ≤ schedule g k u v m := by
  unfold schedule bound
  split
  · exact Nat.le_refl _
  · have step' := Nat.mul_le_mul_left (k-g) (Nat.le_max_right m (v-u))
    rw [Nat.mul_sub_left_distrib] at step'
    rw [Nat.mul_sub_right_distrib, Nat.mul_assoc 2 g u,
      Nat.mul_sub_right_distrib k g v]
    rw [Nat.mul_sub_right_distrib k g v,Nat.mul_sub_right_distrib k g u] at step'
    have := Nat.mul_le_mul_right u (show g ≤ k by omega)
    have high := Nat.mul_le_mul_right u size
    rw [Nat.mul_assoc] at high
    omega

theorem increments {g k u v m : Nat} (price : m ≤ u) :
    schedule g k u v m + m ≤ schedule g (k+1) u v m := by
  have := Nat.le_max_left m (v-u)
  unfold schedule
  split <;> split
  · rw [Nat.succ_mul]; omega
  · rw [show k = g by omega,show g+1-g=1 by omega,Nat.one_mul]; omega
  · omega
  · rw [show k+1-g=k-g+1 by omega,Nat.succ_mul]; omega

theorem least {g k u v m : Nat} (charged : Nat → Nat)
    (covers : ∀ i, i ≤ k → bound g i u v ≤ charged i)
    (floor : ∀ i, i < k → charged i + m ≤ charged (i+1))
    (size : k ≤ 2*g) : schedule g k u v m ≤ charged k := by
  have here := covers k (Nat.le_refl _)
  unfold schedule
  split
  · next le => simpa [bound,le] using here
  · next gt =>
    have gap : ∀ i, g+i ≤ k → g*u + i*m ≤ charged (g+i) := by
      intro i
      induction i with
      | zero => intro le; simpa [bound] using covers g le
      | succ i ih =>
        intro le
        rw [Nat.succ_mul,← Nat.add_assoc]
        exact Nat.le_trans (Nat.add_le_add_right (ih (by omega)) _) (floor _ (by omega))
    have atEnd := gap (k-g) (by omega)
    rw [show g+(k-g)=k by omega] at atEnd
    by_cases small : v-u ≤ m
    · rwa [Nat.max_eq_left small]
    rw [Nat.max_eq_right (by omega : m ≤ v-u),Nat.mul_sub_left_distrib,
      Nat.mul_sub_right_distrib,Nat.mul_sub_right_distrib]
    rw [bound,if_neg gt,Nat.mul_sub_right_distrib,Nat.mul_assoc 2 g u,
      Nat.mul_sub_right_distrib] at here
    have := Nat.mul_le_mul_right u (show g ≤ k by omega)
    have := Nat.mul_le_mul_right u size
    rw [Nat.mul_assoc] at this
    omega

/-- Fifteen one-solo masters, with k=8 already requiring 2984.
The bound at each k is in range. No additive schedule satisfying the
minimum can fit those same 2992 atoms. -/
theorem sequential_gap (charged : Nat → Nat)
    (covers : ∀ i, i ≤ 15 → ∀ a, Possible smallTerms 8 i a → a ≤ charged i)
    (floor : ∀ i, i < 15 → charged i + 3 ≤ charged (i+1)) :
    3005 ≤ charged 15 ∧ (∀ i, i ≤ 15 → ∀ a, Possible smallTerms 8 i a → a ≤ 2992) := by
  obtain ⟨single,pair⟩ := normal (t := smallTerms) (by decide) (by decide)
  have every := fun i (le : i ≤ 15) => sharp (g := 8) (k := i) (by omega) single pair
  constructor
  · exact least (g := 8) (u := 373) (v := 374) charged
      (fun i le => covers i le _ (every i le).1) floor (by decide)
  · intro i le a h
    apply Nat.le_trans ((every i le).2 a h)
    change bound 8 i 373 374 ≤ 2992
    unfold bound
    split <;> omega

end ZeroPools.Groups
