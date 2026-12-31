import Xad.Range

/-! Canonical parent records interpreted by the payment equations. -/
namespace Xad
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat}

structure RingData (F : Type) where
  v : Selector F
  key : F → F
  inverse : F → F
  slot : F → Nat
  original : F → Nat
  effective : F → Nat
  binding : F → Coordinates F
  pad : F
  response : F
  serial : F

variable (m : Encoding F q)

def RingData.record (r : RingData F) (i : F) : Coin :=
  ⟨r.slot i, .serial (m.marker (r.inverse i)), r.effective i⟩

def RingData.chosen (r : RingData F) : Pick :=
  ⟨r.v.indices.map (r.record m), r.record m r.v.point, .serial (m.marker r.serial)⟩

/-- Each lookup refers to a parent record. The inverse coordinate in that
record is a mathematical name, never an exposed wallet secret. A zero key
can be a decoy, but cannot satisfy the selected inverse equation. -/
structure CheckedRing (issued : List Coin) (r : RingData F) : Prop where
  selector : Checked r.v
  count : r.v.indices.length = 16
  keys : Row r.v 1 r.pad r.response r.key
  inverse : Row r.v r.serial r.pad r.response (fun _ => 1)
  canonical : ∀ i ∈ r.v.indices, r.key i ≠ 0 → r.key i * r.inverse i = 1
  records : ∀ i ∈ r.v.indices, r.record m i ∈ issued
  values : ∀ i ∈ r.v.indices, Represents m.direction (r.binding i) (m.ofNat (r.original i))
  oldRange : ∀ i ∈ r.v.indices, r.original i ≤ capacity
  effRange : ∀ i ∈ r.v.indices, r.effective i ≤ capacity

variable {m}

structure Debitable (issued : List Coin) (p : Pick) : Prop where
  member : p.source ∈ issued
  linked : p.bound
  amount : p.source.atoms ≤ capacity

theorem read_candidate {issued r} (h : CheckedRing m issued r) :
    Debitable issued (r.chosen m) := by
  have mem := (one_hot h.selector).1
  have eq := checked_serial h.selector h.keys h.inverse
  have nz := (unique_inverse eq eq).1
  have unique := (unique_inverse eq (h.canonical _ mem nz)).2
  refine ⟨h.records _ mem, ⟨List.mem_map.mpr ⟨_, mem, rfl⟩, ?_⟩, h.effRange _ mem⟩
  simp only [RingData.chosen, RingData.record, unique]

theorem projected_delta {issued r} (h : CheckedRing m issued r) {target : Coordinates F} {a : Nat}
    (ht : Represents m.direction target (m.ofNat a)) :
    Represents m.direction (target.minus (r.binding r.v.point))
      (m.ofNat a - m.ofNat (r.original r.v.point)) :=
  rep_diff ht (h.values _ (one_hot h.selector).1)

def RingData.delta (r : RingData F) (t : Coordinates F) (i : F) := t.minus (r.binding i)

def Current (r : RingData F) := ∀ i ∈ r.v.indices, r.original i = r.effective i

theorem single_projection {issued r} (h : CheckedRing m issued r)
    {t : Coordinates F} {pay : Nat} {l x : F}
    (ht : Represents m.direction t (m.ofNat pay))
    (eq : DeltaRows r.v m.direction l x (r.delta t)) :
    r.original r.v.point % q = pay % q := by
  have same := one_amount h.selector m.nonzero eq (projected_delta h ht)
  exact m.modulus same.symm

theorem paired_projection {issued r s} (hr : CheckedRing m issued r) (hs : CheckedRing m issued s)
    (first : Current r) (second : Current s)
    {u v : Coordinates F} {pay : Nat} {l x : F}
    (empty : Represents m.direction u (m.ofNat 0)) (target : Represents m.direction v (m.ofNat pay))
    (same : r.v.header.b = s.v.header.b)
    (eq : JointDelta r.v s.v m.direction l x (r.delta u) (s.delta v)) :
    (r.effective r.v.point + s.effective s.v.point) % q = pay % q := by
  have amount := two_amounts hr.selector hs.selector same m.nonzero eq
    (projected_delta hr empty) (projected_delta hs target)
  rw [← m.plus, ← m.plus, Nat.zero_add, first _ (one_hot hr.selector).1,
      second _ (one_hot hs.selector).1] at amount
  exact m.modulus amount.symm

def creditTotal (m : Encoding F q) (coords : Coin → Coordinates F) (fee : Nat) :
    List Coin → Coordinates F
  | [] => feePoint m fee
  | c :: cs => (coords c).plus (creditTotal m coords fee cs)

structure CreditCheck (m : Encoding F q) (outs : List Coin) (coords : Coin → Coordinates F) : Prop where
  checked : ∀ c ∈ outs, Digits.CertifiedCredit m (coords c) c

theorem CreditCheck.ranges {outs coords} (h : CreditCheck m outs coords) :
    ∀ c ∈ outs, CreditRange c := fun c hc => (Digits.certified_value (h.checked c hc)).1

theorem CreditCheck.amounts {outs coords} (h : CreditCheck m outs coords) :
    ∀ c ∈ outs, Represents m.direction (coords c) (m.ofNat c.atoms) :=
  fun c hc => (Digits.certified_value (h.checked c hc)).2

theorem target_value {outs coords} (h : CreditCheck m outs coords) (fee : Nat) :
    Represents m.direction (creditTotal m coords fee outs) (m.ofNat (value outs + fee)) := by
  induction outs with
  | nil =>
    simp only [value, total_nil, Nat.zero_add, creditTotal, feePoint, Represents,
      Coordinates.proj, projection, mul_zero, sub_zero]
  | cons c cs ih =>
    have tail : CreditCheck m cs coords := ⟨fun x hx => h.checked x (by simp [hx])⟩
    change Represents _ ((coords c).plus _) (m.ofNat (c.atoms + value cs + fee))
    rw [Nat.add_assoc, m.plus]
    exact rep_sum (h.amounts c (by simp)) (ih tail)

theorem aggregate_value {outs coords} (h : CreditCheck m outs coords) {fee moved : Nat} {mask : F}
    (check : creditTotal m coords fee outs =
      ⟨m.direction.x * mask, m.ofNat moved + m.direction.y * mask⟩) :
    (value outs + fee) % q = moved % q := by
  have hv := target_value h fee
  rw [check] at hv
  unfold Represents Coordinates.proj at hv
  dsimp only at hv
  rw [project_binding] at hv
  exact m.modulus (cancel m.nonzero hv.symm)

end Xad
