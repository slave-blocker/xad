import History

/-! Exact limits of the two sealing rules, relative to the information
that an interval evaluator actually has. No independence of the true
amounts, or completeness of an interval, is presumed. -/
namespace Renewal
open Xad

def SamePayments (g : Range) (t : Table) :=
  ∃ price : Nat → Nat, ∀ r ∈ t, ∀ x, r.span.Has x →
    ∀ d, g.Has d → cutAmount d x = price x

theorem lower_rate {d x : Nat} (high : retainedLimit < d) (pos : 0 < x) :
    cutAmount d x < x := by
  rw [cutAmount,if_neg (Nat.not_le.mpr high),Nat.div_lt_iff_lt_mul (by omega : 0 < d)]
  exact Nat.mul_lt_mul_of_pos_left high pos

theorem straddling {g : Range} {t : Table}
    (low : g.lo ≤ retainedLimit) (high : retainedLimit < g.hi)
    (someValue : ∃ r ∈ t, ∃ x, r.span.Has x ∧ 0 < x) :
    ¬ SamePayments g t := by
  obtain ⟨r,mem,x,bound,pos⟩ := someValue
  rintro ⟨_,price⟩
  have early := price r mem x bound g.lo ⟨Nat.le_refl _,by omega⟩
  have late := price r mem x bound g.hi ⟨by omega,Nat.le_refl _⟩
  rw [cutAmount,if_pos low] at early
  have := lower_rate high pos
  omega

/-- Under the Cartesian product of the current bounds, there is no
stronger rule for a single deterministic price per amount at the cut.
A solver tracking correlations can have more information. -/
theorem receipts_exact {g : Range} {t : Table} (ordered : g.lo ≤ g.hi)
    (someValue : ∃ r ∈ t, ∃ x, r.span.Has x ∧ 0 < x) :
    Allowed .receipts g t true 0 ↔ SamePayments g t := by
  constructor
  · intro test
    exact ⟨cutAmount g.hi,fun _ hr _ hx _ hd => stable_price test hd hr hx⟩
  · intro same
    by_cases small : g.hi ≤ retainedLimit
    · exact .inr (.inl small)
    have big : retainedLimit < g.lo := Nat.lt_of_not_ge
      (fun low => straddling low (Nat.lt_of_not_ge small) someValue same)
    obtain ⟨_,price⟩ := same
    refine .inr (.inr ⟨rfl,rfl,big,(stable_iff ordered t).mpr ?_⟩)
    intro r hr x hx actual h
    exact (price r hr x hx actual h).trans (price r hr x hx g.hi ⟨ordered,Nat.le_refl _⟩).symm

theorem strict_exact {g : Range} (ordered : g.lo ≤ g.hi) (t) :
    Allowed .strict g t true 0 ↔
      ∀ n, g.Has n → n-retainedLimit = g.hi-retainedLimit := by
  rw [strict_iff]
  have h := OrdinalSerial.exact_threshold ordered
  unfold OrdinalSerial.unambiguous at h
  simp only [Range.Has,and_imp,Nat.add_zero,or_comm,h]

/-- At every positive excess the first atom of each positive receipt
is lost. Its second atom is lost at the following exact boundary. -/
theorem exactly_one {g : Nat} (high : retainedLimit < g) (x : Nat) :
    cutAmount g (x+1) = x ↔ x * (g-retainedLimit) ≤ retainedLimit := by
  have upper : cutAmount g (x+1) < x+1 := lower_rate high (Nat.succ_pos x)
  have low : x ≤ cutAmount g (x+1) ↔ x * (g-retainedLimit) ≤ retainedLimit := by
    rw [cutAmount,if_neg (Nat.not_le.mpr high),Nat.le_div_iff_mul_le (by omega : 0 < g),
      Nat.succ_mul,Nat.mul_sub_left_distrib]
    omega
  omega

theorem one_lost {g bound x : Nat} (high : retainedLimit < g) (under : x ≤ bound)
    (near : (bound-1)*(g-retainedLimit) ≤ retainedLimit) :
    cutAmount g x = x-1 := by
  cases x with
  | zero => simp [cutAmount]
  | succ x =>
    rw [Nat.add_sub_cancel]
    exact (exactly_one high x).mpr
      (Nat.le_trans (Nat.mul_le_mul_right _ (show x ≤ bound-1 by omega)) near)

theorem one_lost_band {g : Range} {t : Table} {bound : Nat}
    (high : retainedLimit < g.lo) (ordered : g.lo ≤ g.hi)
    (near : (bound-1)*(g.hi-retainedLimit) ≤ retainedLimit)
    (small : ∀ r ∈ t, r.span.hi ≤ bound) :
    stable g t = true := by
  apply (stable_iff ordered t).mpr
  intro r hr x hx d hd
  have inner := Nat.le_trans hx.2 (small _ hr)
  have hi := Nat.lt_of_lt_of_le high ordered
  have actual := Nat.lt_of_lt_of_le high hd.1
  have margin := Nat.le_trans (Nat.mul_le_mul_left (bound-1)
    (Nat.sub_le_sub_right hd.2 retainedLimit)) near
  exact (one_lost actual inner margin).trans (one_lost hi inner near).symm

/-- A nonempty range of positive reductions with *exactly* priced
credits. The strict policy must still reject this range. -/
theorem positive_window (t : Table) (small : ∀ r ∈ t, r.span.hi ≤ 16502) :
    let g : Range := ⟨retainedLimit+1,retainedLimit+11052329⟩
    Allowed .receipts g t true 0 ∧ ¬ Allowed .strict g t true 0 ∧
    cutAmount (g.hi+1) 16502 < 16501 := by
  refine ⟨.inr (.inr ⟨rfl,rfl,by decide,one_lost_band (by decide) (by decide)
    (by decide) small⟩),?_,by decide⟩
  rw [strict_iff]
  decide

theorem last_credit {v : Tape} {b : Notice} (all : total Sheet.old b.sheets = v.prior.left)
    (clean : v.dust = .exact 0) :
    remaining v b = .exact 0 := by
  unfold remaining
  simp only [oldAfter,all,Nat.sub_self,population,if_true,clean]
  rfl

theorem recover_stock {v : Tape} {b : Notice}
    (all : total Sheet.old b.sheets = v.prior.left) (clean : v.dust = .exact 0)
    (known : v.stock.lo = v.stock.hi)
    (ordered : (gross v b).lo ≤ (gross v b).hi) :
    (gross v b).lo = (gross v b).hi ∧
    (gross v b).hi = (stockBeforeCut v b).hi := by
  simp only [gross,last_credit all clean,Range.meet,Range.sub,Range.exact,stockBeforeCut,
    Range.flow,known,Nat.sub_zero] at ordered ⊢
  omega

end Renewal
