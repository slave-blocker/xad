import Xad.Encoding

/-! Arithmetic counterpart of compact/digits/classic.rs. This covers
every allowed maximum, including cut-dependent remainder ranges. -/
namespace Xad.Classic

structure Place where
  top : Nat
  weight : Nat
  deriving DecidableEq, Repr

def Place.span (p : Place) := p.top * p.weight

/-- At each step integers 0 through covered-1 are already representable. -/
inductive Plan : Nat → Nat → List Place → Prop
  | done {p} : Plan p p []
  | add {p n w d ps} : 1 ≤ w → w ≤ p → (d = 1 ∨ d = 4 ∨ d = 5) →
      Plan (p + d * w) n ps → Plan p n (⟨d,w⟩ :: ps)

def bits : Nat → Nat → Nat → List Place
  | 0, _, _ => []
  | fuel+1, n, p =>
    if p = n then [] else
    let w := min (n - p) p
    ⟨1,w⟩ :: bits fuel n (p+w)

def finish (n p : Nat) : List Place :=
  let r := n - p
  if p < r ∧ r ≤ 4*p ∧ r % 4 = 0 then [⟨4,r / 4⟩]
  else bits 6 n p

def sixes : Nat → Nat → Nat → List Place
  | 0, n, p => finish n p
  | fuel+1, n, p =>
    if p ≤ n / 6 then ⟨5,p⟩ :: sixes fuel n (p*6)
    else finish n p

def places (top : Nat) := sixes 14 (top+1) 1

theorem bits_ok {fuel n p : Nat} (pos : 0 < p) (le : p ≤ n) (room : n ≤ p * 2^fuel) :
    Plan p n (bits fuel n p) := by
  induction fuel generalizing p with
  | zero =>
    simp only [Nat.pow_zero, Nat.mul_one] at room
    have := Nat.le_antisymm le room
    subst n
    exact .done
  | succ k ih =>
    rw [bits]
    split
    · next eq => subst n; exact .done
    · refine .add (by omega) (by omega) (.inl rfl) ?_
      rw [Nat.one_mul]
      apply ih (by omega) (by omega)
      by_cases endNow : n-p ≤ p
      · rw [Nat.min_eq_left endNow, Nat.add_sub_of_le le]
        exact Nat.le_mul_of_pos_right _ (Nat.pow_pos (by decide))
      · rw [Nat.min_eq_right (by omega)]
        rw [Nat.pow_succ, Nat.mul_comm (2^k), ← Nat.mul_assoc] at room
        simpa [Nat.mul_two] using room

theorem finish_ok {n p : Nat} (pos : 0 < p) (le : p ≤ n) (room : n < p * 6) :
    Plan p n (finish n p) := by
  unfold finish
  dsimp only
  split
  · have eq : p + 4 * ((n-p)/4) = n := by omega
    refine .add (by omega) (by omega) (.inr (.inl rfl)) ?_
    rw [eq]
    exact .done
  · apply bits_ok pos le
    omega

theorem sixes_ok {fuel n p : Nat} (pos : 0 < p) (le : p ≤ n)
    (room : n < p * 6^(fuel+1)) : Plan p n (sixes fuel n p) := by
  induction fuel generalizing p with
  | zero => exact finish_ok pos le (by simpa using room)
  | succ k ih =>
    rw [sixes]
    split
    · refine .add pos (Nat.le_refl _) (.inr (.inr rfl)) ?_
      rw [show p + 5*p = p*6 by omega]
      apply ih (by omega) (by omega)
      rwa [Nat.pow_succ, Nat.mul_comm (6^(k+1)), ← Nat.mul_assoc] at room
    · exact finish_ok pos le (by omega)

theorem all_maxima {top : Nat} (cap : top ≤ capacity) :
    Plan 1 (top+1) (places top) := by
  apply sixes_ok (by decide) (by omega)
  unfold capacity at cap
  omega

theorem span_exact {p n ps} (valid : Plan p n ps) :
    p + total Place.span ps = n := by
  induction valid with
  | done => exact Nat.add_zero _
  | add _ _ _ _ ih =>
    simp only [total_cons, Place.span]
    omega

def shape (d : Digit) : Place := ⟨d.top,d.weight⟩

theorem shape_span (ds : List Digit) :
    total Place.span (ds.map shape) = total Digit.span ds := by
  induction ds with
  | nil => rfl
  | cons d ds ih => simp only [List.map_cons, total_cons, ih, Place.span, shape, Digit.span,
      Nat.mul_comm d.top]

/-- Every last digit shifts an interval by at most its width. -/
theorem one_place {x p w d : Nat} (h : x < p + d*w) (hi : w ≤ p) :
    ∃ a b, a < p ∧ b ≤ d ∧ x = a + w*b := by
  induction d with
  | zero => exact ⟨x,0,by simpa using h, by decide, by simp⟩
  | succ d ih =>
    by_cases small : x < p + d*w
    · obtain ⟨a,b,ha,hb,eq⟩ := ih small
      exact ⟨a,b,ha,by omega,eq⟩
    · rw [Nat.succ_mul] at h
      exact ⟨x - (d+1)*w, d+1, by rw [Nat.succ_mul]; omega, Nat.le_refl _,
        by rw [Nat.mul_comm w, Nat.succ_mul]; omega⟩

theorem coverage {p n ps x} (valid : Plan p n ps) (h : x < n) :
    ∃ a ds, a < p ∧ ds.map shape = ps ∧ (∀ d ∈ ds, d.digit ≤ d.top) ∧
      x = a + total Digit.term ds := by
  induction valid with
  | done => exact ⟨x, [], h, rfl, by simp, by simp⟩
  | @add p n w d ps _ hi _ _ ih =>
    obtain ⟨y,ds,hy,rfl,good,eq⟩ := ih h
    obtain ⟨a,b,ha,hb,rfl⟩ := one_place hy hi
    refine ⟨a, ⟨d,w,b⟩::ds, ha, rfl, ?_, ?_⟩
    · intro digit mem
      rcases List.mem_cons.mp mem with rfl | old
      · exact hb
      · exact good _ old
    · simpa only [total_cons, Digit.term, Nat.add_assoc] using eq

def Encodes (ps : List Place) (x : Nat) :=
  ∃ ds : List Digit, ds.map shape = ps ∧ (∀ d ∈ ds, d.digit ≤ d.top) ∧
    total Digit.term ds = x

theorem exact_interval {top x : Nat} (cap : top ≤ capacity) :
    Encodes (places top) x ↔ x ≤ top := by
  have plan := all_maxima cap
  constructor
  · rintro ⟨ds, shapeOK, good, rfl⟩
    have equal := span_exact plan
    rw [← shapeOK, shape_span] at equal
    exact digit_bound ds top good (by omega)
  · intro hx
    obtain ⟨a,ds,ha,ok,good,eq⟩ := coverage plan (show x < top+1 by omega)
    exact ⟨ds,ok,good,by omega⟩

end Xad.Classic
