import Privacy

/-! Conservative bounds derived only from public positions. An interval is
inclusive. Empty intervals are useful as the identity of a hull. -/
namespace Renewal
open Xad

structure Range where
  lo : Nat
  hi : Nat
  deriving Repr, DecidableEq

namespace Range

def Has (b : Range) (x : Nat) := b.lo ≤ x ∧ x ≤ b.hi
def exact (x : Nat) : Range := ⟨x,x⟩
def empty : Range := ⟨capacity,0⟩
def hull (a b : Range) : Range := ⟨min a.lo b.lo,max a.hi b.hi⟩
def meet (a b : Range) : Range := ⟨max a.lo b.lo,min a.hi b.hi⟩
def add (a b : Range) : Range := ⟨a.lo+b.lo,a.hi+b.hi⟩
def sub (a b : Range) : Range := ⟨a.lo-b.hi,a.hi-b.lo⟩
def flow (a : Range) (j burn : Nat) : Range := ⟨a.lo+j-burn,a.hi+j-burn⟩
def clip (a : Range) (k : Nat) : Range := ⟨min a.lo k,min a.hi k⟩
def Within (a b : Range) := b.lo ≤ a.lo ∧ a.hi ≤ b.hi

variable {a b : Range} {x y : Nat}

theorem point (n : Nat) : (exact n).Has n := ⟨Nat.le_refl _,Nat.le_refl _⟩
theorem Has.left (h : a.Has x) (b : Range) : (a.hull b).Has x :=
  ⟨Nat.le_trans (Nat.min_le_left _ _) h.1,Nat.le_trans h.2 (Nat.le_max_left _ _)⟩
theorem Has.right (h : b.Has x) (a : Range) : (a.hull b).Has x :=
  ⟨Nat.le_trans (Nat.min_le_right _ _) h.1,Nat.le_trans h.2 (Nat.le_max_right _ _)⟩
theorem Has.meet (hx : a.Has x) (hy : b.Has x) : (a.meet b).Has x :=
  ⟨Nat.max_le.mpr ⟨hx.1,hy.1⟩, Nat.le_min.mpr ⟨hx.2,hy.2⟩⟩
theorem Has.add (hx : a.Has x) (hy : b.Has y) : (a.add b).Has (x+y) :=
  ⟨Nat.add_le_add hx.1 hy.1,Nat.add_le_add hx.2 hy.2⟩
theorem Has.sub (hx : a.Has x) (hy : b.Has y) : (a.sub b).Has (x-y) :=
  by simp only [Has,Range.sub] at *; omega
theorem Has.flow (hx : a.Has x) (j burn : Nat) : (a.flow j burn).Has (x+j-burn) := by
  simp only [Has,Range.flow] at *
  omega
theorem Has.clip (hx : a.Has x) (k : Nat) : (a.clip k).Has (min x k) := by
  simp only [Has,Range.clip] at *
  omega
theorem Has.wider (hx : a.Has x) (ab : a.Within b) : b.Has x :=
  ⟨Nat.le_trans ab.1 hx.1, Nat.le_trans hx.2 ab.2⟩
theorem Has.order (hx : a.Has x) : a.lo ≤ a.hi := Nat.le_trans hx.1 hx.2
theorem meet_left (a b : Range) : (a.meet b).Within a :=
  ⟨Nat.le_max_left _ _,Nat.min_le_left _ _⟩

end Range

/-- Monotonicity in the input and antitonicity in the cut denominator. -/
theorem cut_mono {x y : Nat} (le : x ≤ y) (g : Nat) : cutAmount g x ≤ cutAmount g y := by
  unfold cutAmount
  split
  · exact le
  · rename_i h
    apply (Nat.le_div_iff_mul_le (by omega : g > 0)).mpr
    exact Nat.le_trans (Nat.div_mul_le_self _ _) (Nat.mul_le_mul_right _ le)

theorem cut_anti {g h : Nat} (le : g ≤ h) (x : Nat) :
    cutAmount h x ≤ cutAmount g x := by
  by_cases small : g ≤ retainedLimit
  · rw [show cutAmount g x = x by simp [cutAmount,small]]
    exact OrdinalSerial.cut_subset h x
  · simp only [cutAmount,if_neg small,if_neg (show ¬h ≤ retainedLimit by omega)]
    apply (Nat.le_div_iff_mul_le (by omega : g > 0)).mpr
    exact Nat.le_trans (Nat.mul_le_mul_left _ le) (Nat.div_mul_le_self _ _)

/-- Positions are local to the authenticated period. No amount, tag, or
choice of a real slot is used in this representation. -/
structure Record where
  slot : Nat
  span : Range
  deriving Repr, DecidableEq

abbrev Table := List Record

def reward (c : Coin) : Record := ⟨c.slot,.exact c.atoms⟩
def price (g : Nat) (r : Record) : Record :=
  ⟨r.slot,⟨cutAmount g r.span.lo,cutAmount g r.span.hi⟩⟩

/-- Unlike a set inclusion, alignment counts every issued occurrence once.
The hidden coin and the public record share a slot. -/
inductive Aligned : Table → List Coin → Prop
  | nil : Aligned [] []
  | cons {t cs r c} : r.slot = c.slot → r.span.Has c.atoms →
      Aligned t cs → Aligned (r :: t) (c :: cs)

theorem Aligned.append {t cs u ds} (a : Aligned t cs) (b : Aligned u ds) :
    Aligned (t ++ u) (cs ++ ds) := by
  induction a with
  | nil => exact b
  | cons eq h _ ih => exact .cons eq h ih

theorem Aligned.length {t cs} (a : Aligned t cs) : t.length = cs.length := by
  induction a <;> simp_all

theorem rewards (cs : List Coin) : Aligned (cs.map reward) cs := by
  induction cs with
  | nil => exact .nil
  | cons c cs ih => exact .cons rfl (Range.point _) ih

theorem Aligned.price {t cs} (a : Aligned t cs) (g : Nat) :
    Aligned (t.map (Renewal.price g)) (cs.map (scaled g)) := by
  induction a with
  | nil => exact .nil
  | cons eq h _ ih => exact .cons eq ⟨cut_mono h.1 g,cut_mono h.2 g⟩ ih

/-- Reference linear lookup. A canonical slot index can implement the
same function. A repeated key widens the result. -/
def lookup (key : Nat) : Table → Range
  | [] => .empty
  | r :: rs =>
    if r.slot = key then r.span.hull (lookup key rs) else lookup key rs

theorem Aligned.lookup {t cs} (a : Aligned t cs) {c : Coin} (mem : c ∈ cs) :
    (Renewal.lookup c.slot t).Has c.atoms := by
  induction a with
  | nil => simp at mem
  | @cons t cs r x eq h _ ih =>
    rcases List.mem_cons.mp mem with rfl | rest
    · rw [Renewal.lookup, if_pos eq]
      exact h.left _
    · rw [Renewal.lookup]
      split
      · exact (ih rest).right _
      · exact ih rest

def row (t : Table) : List Nat → Range
  | [] => .empty
  | i :: is => (lookup i t).hull (row t is)

theorem row_mem {t : Table} {is : List Nat} {i x : Nat} (mem : i ∈ is)
    (bound : (lookup i t).Has x) : (row t is).Has x := by
  induction is with
  | nil => simp at mem
  | cons j js ih =>
    rcases List.mem_cons.mp mem with rfl | tail
    · exact bound.left _
    · exact (ih tail).right _

def slots (p : Pick) := p.row.map Coin.slot
def estimate (t : Table) : List (List Nat) → Range
  | [] => .exact 0
  | is :: rows => (row t is).add (estimate t rows)

theorem selected_slot {t issued p} (a : Aligned t issued) (h : Debitable issued p) :
    (row t (slots p)).Has p.source.atoms :=
  row_mem (List.mem_map.mpr ⟨p.source,h.linked.1,rfl⟩) (a.lookup h.member)

theorem selected_total {t issued ps} (a : Aligned t issued) (linked : Bound ps)
    (members : selected ps ⊆ issued) :
    (estimate t (ps.map slots)).Has (value (selected ps)) := by
  induction ps with
  | nil => exact Range.point _
  | cons p ps ih =>
    have head : p.source ∈ issued := members (List.mem_cons.mpr (.inl rfl))
    have visible := row_mem (is := slots p)
      (List.mem_map.mpr ⟨p.source,(linked p (by simp)).1,rfl⟩) (a.lookup head)
    exact visible.add (ih (fun x hx => linked x (by simp [hx]))
      (fun _ hx => members (List.mem_cons.mpr (.inr hx))))

end Renewal
