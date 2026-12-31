import Payable

/-! Payment-level refinement of the public fee-aware adjustment.
The verifier checks delta rows against each public deduction. The proof
below converts that check into the existing monetary specification. The
auxiliary rows in the proof are never supplied by a wallet or verified
instead of the public rows. -/
namespace Renewal.Single
open Xad Xad.Scalar Xad.Scalar.Laws Offsets
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {r : RingData F} {issued : List Coin}
variable {g : Range} {t : Table} {p : Policy} {actual : Nat}

theorem row_transport {v : Selector F} {c l x : F} {f h : F → F}
    (ok : Scalar.Checked v) (src : Row v c l x f) (eq : f v.point = h v.point) :
    Row v c l x h := by
  have rep := (row_equation ok src).trans eq
  rw [← read_row ok h,mul_sub,mul_front c] at rep
  refine ⟨c*l - dot h v.s v.indices,(sub_add _ _).symm,?_⟩
  rw [mul_sub]
  have key := congrArg (fun z => z + v.header.b * (c*l)) rep
  dsimp only at key
  rw [sub_add] at key
  rw [key]
  apply add_cancel (z := v.header.b * dot h v.s v.indices)
  rw [add_comm _ (v.header.b * (c*l)),add_assoc,sub_add,
      add_comm (_ - _) (dot h v.y _),add_assoc (dot h v.y _),sub_add,add_comm]

/-- No assumption that the adjusted decoys represent nonnegative
amounts. Only the original coordinates and the checked receipt need
natural bounds for this lift. -/
theorem selected {u : Coordinates F} {pay : Nat} {shift : F → Nat} {l x : F}
    (hq : 2^254 ≤ q) (ring : CheckedRing m issued r)
    (bound : pay ≤ 2*capacity) (cap : shift r.v.point ≤ capacity)
    (target : Represents m.direction u (m.ofNat pay))
    (rows : DeltaRows r.v m.direction l x ((adjusted m r shift).delta u)) :
    r.original r.v.point = pay + shift r.v.point := by
  have mem := (one_hot ring.selector).1
  have val := ring.values _ mem
  have delta : Represents m.direction (feePoint m (shift r.v.point)) (m.ofNat (shift r.v.point)) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
  have same := one_amount ring.selector m.nonzero rows (rep_diff target (rep_diff val delta))
  have add := sub_add (m.ofNat (r.original r.v.point)) (m.ofNat (shift r.v.point))
  rw [← same,← m.plus] at add
  exact lift_transfer hq (by have := ring.oldRange _ mem; omega) (by omega) (m.modulus add.symm)

def shift (g top : Nat) (t : Table) (r : RingData F) (i : F) :=
  Payable.amount g top (lookup (r.slot i) t)

def actualLoss (g : Nat) (r : RingData F) (i : F) := loss g (r.original i)

theorem reprice (ring : CheckedRing m issued r) (auth : Authenticated r t actual)
    (rule : Allowed p g t true 0) (value : g.Has actual) :
    CheckedRing m issued (adjusted m r (actualLoss g.hi r)) := by
  refine ⟨ring.selector,ring.count,ring.keys,ring.inverse,ring.canonical,
    ring.records,?_,ring.effRange,ring.effRange⟩
  intro i hi
  obtain ⟨entry,mem,_,span⟩ := auth.records i hi
  apply price_shift (ring.values i hi)
  change r.original i = r.effective i + actualLoss g.hi r i
  rw [auth.pricing i hi,stable_price rule value mem span]
  exact charged _ _

/-- All public offsets come from the parent tables and the signed
fee and coverage. The private adjustment is only a specification
witness used to reuse the monetary theorem. -/
theorem one_column {coords : Coin → Coordinates F} {out : Coin} {n fee offer}
    (hq : 2^254 ≤ q) (ring : CheckedRing m issued r) (auth : Authenticated r t actual)
    (rule : Allowed p g t true 0) (value : g.Has actual)
    (mode : Uniform.Mode fee n offer) (pos : 0 < n) (fees : 2 ≤ fee ∧ fee ≤ capacity)
    (proof : Digits.Ranged m ((coords out).minus (feePoint m 1)) (out.atoms-1) (n-1))
    (positive : 0 < out.atoms)
    (pass : Payable.ready g.hi fee (fee+n) t (r.v.indices.map r.slot) = true)
    (rows : ∃ l x, DeltaRows r.v m.direction l x
      ((adjusted m r (shift g.hi (fee+n) t r)).delta ((Lane.mk r out fee).target m coords))) :
    let a : Lane F := ⟨adjusted m r (actualLoss g.hi r),out,fee⟩
    Pricing m issued coords a offer ∧ a.ring.chosen m = r.chosen m ∧
      (r.chosen m).source.atoms = out.atoms + fee := by
  have high : n ≤ capacity := by unfold Uniform.Mode at mode; omega
  have bounded := digit_witness_le (Digits.ranged_value proof).1
  have cert : OrdinalSerial.Certified m (coords out) out :=
    ⟨_,_,(Nat.sub_add_cancel positive).symm,by omega,proof⟩
  have price := OrdinalSerial.certify cert
  have known : Represents m.direction (feePoint m fee) (m.ofNat fee) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
  let target := (Lane.mk r out fee).target m coords
  have pay : Represents m.direction target (m.ofNat (out.atoms+fee)) := by
    rw [m.plus]; exact rep_sum price.amount known
  let i := r.v.point
  have hi := (one_hot ring.selector).1
  obtain ⟨entry,mem,slot,span⟩ := auth.records i hi
  have view := in_lookup mem span
  rw [slot] at view
  simp only [Payable.ready,List.length_map,ring.count,beq_self_eq_true,Bool.true_and,List.all_eq_true] at pass
  have ready := pass _ (List.mem_map.mpr ⟨i,hi,rfl⟩)
  change Payable.test g.hi fee (fee+n) (lookup (r.slot i) t) = true at ready
  have cap : shift g.hi (fee+n) t r i ≤ capacity := by
    simp only [Payable.test,decide_eq_true_eq] at ready
    have le := (Payable.endpoints (g := g.hi) (fee := fee) (top := fee+n) view.order).2.1.2
    exact Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans le ready.2.1)
  obtain ⟨l,x,delta⟩ := rows
  have eq := selected hq ring (by omega : out.atoms+fee ≤ 2*capacity) cap pay delta
  have fixed := (Payable.exact ready view (by omega : fee < out.atoms+fee) (by omega)).mp eq
  have same : shift g.hi (fee+n) t r r.v.point = actualLoss g.hi r r.v.point := by
    change cutAmount g.hi (r.original r.v.point) = out.atoms+fee at fixed
    unfold actualLoss loss
    omega
  have agree : (adjusted m r (shift g.hi (fee+n) t r)).delta target r.v.point =
      (adjusted m r (actualLoss g.hi r)).delta target r.v.point := by
    simp only [RingData.delta,adjusted,same]
  let a : Lane F := ⟨adjusted m r (actualLoss g.hi r),out,fee⟩
  have final : Unchanged m a coords :=
    ⟨fun _ _ => rfl,l,x,row_transport ring.selector delta.1 (congrArg Coordinates.x agree),
      row_transport ring.selector delta.2 (congrArg Coordinates.y agree)⟩
  have accepted := Uniform.one_receipt mode pos fees (reprice ring auth rule value)
    proof positive (.inl final)
  exact ⟨accepted,rfl,OrdinalSerial.exact_lane hq accepted.lane⟩

end Renewal.Single
