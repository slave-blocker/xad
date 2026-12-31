import SoloOnly

/-! A public, deterministic shortcut for an earlier reduction.
If the reduction of each ring member is constant over its authenticated
interval, adjust that member's normalized funding binding by the known
deduction. No private source-dependent choice is needed. -/
namespace Renewal.Offsets
open Xad Xad.Scalar

def loss (g x : Nat) := x - cutAmount g x

theorem charged (g x : Nat) : x = cutAmount g x + loss g x :=
  (Nat.add_sub_of_le (OrdinalSerial.cut_subset g x)).symm

theorem slope {x y : Nat} (order : x ≤ y) (g : Nat) :
    cutAmount g y ≤ cutAmount g x + (y-x) := by
  let d := max retainedLimit g
  have pos : 0 < d := Nat.lt_of_lt_of_le retained_positive (Nat.le_max_left _ _)
  have tail : x * retainedLimit < (x*retainedLimit/d + 1)*d := by
    exact (Nat.div_lt_iff_lt_mul pos).mp (Nat.lt_succ_self _)
  have change := Nat.mul_le_mul_left (y-x) (show retainedLimit ≤ d from Nat.le_max_left _ _)
  have sum : y*retainedLimit = x*retainedLimit + (y-x)*retainedLimit := by
    rw [← Nat.add_mul,Nat.add_sub_of_le order]
  rw [Disclosure.normalized,Disclosure.normalized]
  change y*retainedLimit/d ≤ x*retainedLimit/d + (y-x)
  apply Nat.le_of_lt_succ
  rw [Nat.div_lt_iff_lt_mul pos,Nat.succ_eq_add_one,Nat.add_right_comm _ (y-x) 1,Nat.add_mul]
  omega

theorem loss_mono {x y : Nat} (le : x ≤ y) (g) : loss g x ≤ loss g y := by
  have h := slope le g
  unfold loss
  omega

def deduction (g : Nat) (span : Range) : Option Nat :=
  let k := loss g span.lo
  if k = loss g span.hi then some k else none

theorem deduction_iff {g k : Nat} {b : Range} (ord : b.lo ≤ b.hi) :
    deduction g b = some k ↔ ∀ x, b.Has x → x = cutAmount g x + k := by
  constructor
  · intro test x hx
    unfold deduction at test; dsimp only at test
    split at test
    · have lo := loss_mono hx.1 g
      have hi := loss_mono hx.2 g
      have exact := charged g x
      have := Option.some.inj test
      omega
    · contradiction
  · intro same
    have low := same _ ⟨Nat.le_refl _,ord⟩
    have high := same _ ⟨ord,Nat.le_refl _⟩
    have a : loss g b.lo = k := by unfold loss; omega
    have z : loss g b.hi = k := by unfold loss; omega
    simp [deduction,a,z]

/-- Use the entire public hull for a slot. Missing slots fail closed. -/
def forSlot (g : Nat) (t : Table) (slot : Nat) : Option Nat :=
  let b := lookup slot t
  if b.lo ≤ b.hi then deduction g b else none

def ready (g : Nat) (t : Table) (slots : List Nat) : Bool :=
  slots.length == 16 && slots.all fun i => (forSlot g t i).isSome

theorem in_lookup {a : Record} {t : Table} {x : Nat}
    (mem : a ∈ t) (inside : a.span.Has x) : (lookup a.slot t).Has x := by
  induction t with
  | nil => simp at mem
  | cons b t ih =>
    rcases List.mem_cons.mp mem with rfl | rest
    · rw [lookup,if_pos rfl]; exact inside.left _
    · rw [lookup]
      split
      · exact (ih rest).right _
      · exact ih rest

theorem slot_exact {g i k x : Nat} {t : Table} (hit : (lookup i t).Has x)
    (test : forSlot g t i = some k) : x = cutAmount g x + k := by
  simp only [forSlot,if_pos hit.order] at test
  exact (deduction_iff hit.order).mp test x hit

theorem near {b : Range} {g : Nat}
    (ordered : b.lo ≤ b.hi) (positive : 0 < b.lo)
    (small : b.hi ≤ 16502) (cut : retainedLimit < g) (limit : g ≤ retainedLimit+11052329) :
    deduction g b = some 1 := by
  apply (deduction_iff ordered).mpr
  intro x hx
  have le : (16502-1)*(g-retainedLimit) ≤ retainedLimit := by
    unfold retainedLimit reserve capacity maxProver period at *
    omega
  rw [one_lost cut (Nat.le_trans hx.2 small) le]
  have low := hx.1
  omega

theorem zero_boundary {g hi : Nat} (cut : retainedLimit < g) (pos : 0 < hi) :
    deduction g ⟨0,hi⟩ = none := by
  have charged := lower_rate cut pos
  have different : loss g 0 ≠ loss g hi := by unfold loss; omega
  simp [deduction,different]

theorem two_losses :
    deduction (retainedLimit+11052329) ⟨1,16502⟩ = some 1 ∧
    deduction (retainedLimit+11052330) ⟨1,16502⟩ = none := by decide

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {r : RingData F} {issued : List Coin}
variable {g : Range} {t : Table} {p : Policy} {actual : Nat}

def adjusted (m : Encoding F q) (r : RingData F) (offset : F → Nat) : RingData F :=
  { r with
    original := r.effective
    binding := fun i => (r.binding i).minus (feePoint m (offset i)) }

theorem price_shift {u : Coordinates F} {x y k : Nat}
    (source : Represents m.direction u (m.ofNat x)) (eq : x = y+k) :
    Represents m.direction (u.minus (feePoint m k)) (m.ofNat y) := by
  have known : Represents m.direction (feePoint m k) (m.ofNat k) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,Laws.mul_zero,sub_zero]
  have diff := rep_diff source known
  have pay : m.ofNat y + m.ofNat k = m.ofNat x := by rw [← m.plus,eq]
  rw [← eq_sub_of_add pay] at diff
  exact diff

/-- All 16 deductions must be derived from authenticated parent slots.
In particular, the value interval here precedes the cut, not the
already scaled interval in the subsequent retained table. -/
structure Authenticated (r : RingData F) (t : Table)
    (actual : Nat) : Prop where
  records : ∀ i ∈ r.v.indices, ∃ entry ∈ t, entry.slot = r.slot i ∧
    entry.span.Has (r.original i)
  pricing : ∀ i ∈ r.v.indices, r.effective i = cutAmount actual (r.original i)

structure Known (r : RingData F) (offset : F → Nat) (t : Table) (g : Range)
    (actual : Nat) : Prop where
  auth : Authenticated r t actual
  publicOffset : ∀ i ∈ r.v.indices, forSlot g.hi t (r.slot i) = some (offset i)

omit [Laws F] in
theorem ready_iff (ring : CheckedRing m issued r) (auth : Authenticated r t actual) :
    ready g.hi t (r.v.indices.map r.slot) = true ↔ ∃ offset, Known r offset t g actual := by
  simp only [ready,List.length_map,ring.count,beq_self_eq_true,Bool.true_and,List.all_eq_true]
  constructor
  · intro test
    refine ⟨fun i => (forSlot g.hi t (r.slot i)).getD 0,auth,?_⟩
    intro i hi
    have result := test _ (List.mem_map.mpr ⟨i,hi,rfl⟩)
    cases e : forSlot g.hi t (r.slot i) <;> simp_all
  · rintro ⟨offset,w⟩ j h
    obtain ⟨i,hi,rfl⟩ := List.mem_map.mp h
    rw [w.publicOffset i hi]; rfl

omit [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F] in
theorem unique {first second} (a : Known r first t g actual) (b : Known r second t g actual)
    (i) (hi : i ∈ r.v.indices) : first i = second i :=
  Option.some.inj ((a.publicOffset i hi).symm.trans (b.publicOffset i hi))

theorem direct {offset} (ring : CheckedRing m issued r) (w : Known r offset t g actual)
    (rule : Allowed p g t true 0) (value : g.Has actual) :
    CheckedRing m issued (adjusted m r offset) ∧ Current (adjusted m r offset) ∧
    (adjusted m r offset).chosen m = r.chosen m := by
  refine ⟨⟨ring.selector,ring.count,ring.keys,ring.inverse,ring.canonical,
    ring.records,?_,ring.effRange,ring.effRange⟩,fun _ _ => rfl,rfl⟩
  intro i hi
  obtain ⟨entry,mem,slot,span⟩ := w.auth.records i hi
  have hit := in_lookup mem span
  rw [slot] at hit
  have step := slot_exact hit (w.publicOffset i hi)
  have earlier := stable_price rule value mem span
  apply price_shift (ring.values i hi)
  change r.original i = r.effective i + offset i
  rw [w.auth.pricing i hi,earlier]
  exact step

/-- Check the usual current-price delta on the adjusted bindings.
The selected record and debit marker are exactly the original ones. -/
theorem one_column {offset coords out fee} (hq : 2^254 ≤ q) (ring : CheckedRing m issued r)
    (w : Known r offset t g actual) (rule : Allowed p g t true 0) (value : g.Has actual)
    (feeOK : 2 ≤ fee ∧ fee ≤ capacity) (credit : OrdinalSerial.Certified m (coords out) out)
    (rows : ∃ l x, DeltaRows r.v m.direction l x
      ((adjusted m r offset).delta ((Lane.mk (adjusted m r offset) out fee).target m coords))) :
    let a : Lane F := ⟨adjusted m r offset,out,fee⟩
    Pricing m issued coords a none ∧ (r.chosen m).source.atoms = out.atoms + fee := by
  obtain ⟨valid,now,same⟩ := direct ring w rule value
  have accepted : OrdinalSerial.RenewalLane m issued coords ⟨adjusted m r offset,out,fee⟩ :=
    ⟨valid,feeOK,credit,.inl ⟨now,rows⟩⟩
  exact ⟨.plain accepted,by rw [← same]; exact OrdinalSerial.exact_lane hq accepted⟩

end Renewal.Offsets
