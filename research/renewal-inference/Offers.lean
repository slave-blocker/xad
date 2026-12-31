import Progress
import Packing

/-! A deterministic optional quote for one independent renewal, computable
from the validated parent. No prediction of other users' amounts. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame due)

def base (v : Tape) :=
  v.current.hi + subsidy (nextHeight v.tip) + due (nextHeight v.tip)

def room (v : Tape) := retainedLimit - base v

theorem room_cap (v : Tape) : room v ≤ capacity :=
  Nat.le_trans (Nat.sub_le _ _) (Nat.sub_le _ _)

/-- The largest cap which works for every value up to it on the forward
test with no reliance on burns, correlations, or a positive reduction. -/
theorem quote_exact {v : Tape} {k : Nat} (positive : 0 < k) :
    k ≤ room v ↔ ∀ x ≤ k, base v + x ≤ retainedLimit := by
  unfold room
  constructor
  · intro _ _ _; omega
  · intro h; have := h k (Nat.le_refl _); omega

def members : List Sheet → List RenewalInput
  | [] => []
  | .standard .. :: ss => members ss
  | .cross ps :: ss => ps ++ members ss

theorem sumInputs_append (t : Table) (ps qs : List RenewalInput) :
    sumInputs t (ps ++ qs) = (sumInputs t ps).add (sumInputs t qs) := by
  induction ps with
  | nil => simp [sumInputs,Range.exact,Range.add]
  | cons p ps ih =>
    change (p.gross t).add (sumInputs t (ps ++ qs)) = _
    rw [ih,sumInputs]
    simp only [Range.add,Nat.add_assoc]

theorem member_total (t : Table) (ss : List Sheet) :
    incoming t ss = sumInputs t (members ss) := by
  induction ss with
  | nil => rfl
  | cons a xs ih =>
    cases a with
    | standard => simp [incoming,Sheet.imports,members,ih,Range.exact,Range.add]
    | cross => simp only [incoming,Sheet.imports,members,sumInputs_append,ih]

theorem capped_high {t k} {a : RenewalInput} (cap : a.offer = some k) :
    (a.gross t).hi ≤ k := by
  simp only [RenewalInput.gross,cap]
  exact Nat.min_le_left _ _

/-- A common offer for a group of known size. Unused room of up to
count-1 atoms is harmless. A solo uses the entire available margin. -/
def quoted (v : Tape) (ss : List Sheet) :=
  let ps := members ss
  0 < ps.length ∧ ps.length ≤ room v ∧
  ∀ a ∈ ps, a.offer = some (room v / ps.length)

theorem sumInputs_cap {t : Table} {ps : List RenewalInput} {k : Nat}
    (cap : ∀ a ∈ ps, a.offer = some k) :
    (sumInputs t ps).hi ≤ ps.length * k := by
  induction ps with
  | nil => simp [sumInputs,Range.exact]
  | cons a ps ih =>
    have head := capped_high (t := t) (cap a (by simp))
    have tail := ih (fun z hz => cap z (by simp [hz]))
    simp only [List.length_cons,Nat.succ_mul,sumInputs,Range.add]
    omega

theorem quote_fits {v : Tape} {b : Notice} (height : b.height = nextHeight v.tip)
    (normal : b.extra = 0) (rates : quoted v b.sheets) :
    (byRows v b).hi + due b.height ≤ retainedLimit := by
  obtain ⟨pos,enough,all⟩ := rates
  have sum := sumInputs_cap (t := v.prior.table) all
  have roomBound := Nat.le_trans sum (Nat.mul_div_le (room v) (members b.sheets).length)
  have pay := (quote_exact (v := v) (k := room v) (by omega)).mp
    (Nat.le_refl _) _ roomBound
  simp only [byRows,Range.flow,Range.add,member_total,Notice.issuance,normal,height]
  unfold base at pay
  omega

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {v : Tape} {s : State} {f : Frame F}
variable {ss : List Sheet} {p : Policy} {e : Nat}

/-- All ordinary traffic in the same frame can be left in place.
No assumption that other owners cooperate or arrive at this height. -/
theorem quote_accepted (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (schedule : Scheduled v f e) (normal : f.award = 0) (rates : quoted v ss) :
    Audit p v (notice f ss) e :=
  room_suffices hq tr h schedule (quote_fits schedule.height normal rates)

theorem solo_accepted {a : RenewalInput} (hq : 2^254 ≤ q) (tr : Tracks v s)
    (h : Checked m s f ss) (schedule : Scheduled v f e) (normal : f.award = 0)
    (solo : members ss = [a]) (price : a.offer = some (room v))
    (fits : a.fee + 1 ≤ room v) :
    Audit p v (notice f ss) e := by
  apply quote_accepted hq tr h schedule normal
  simp only [quoted,solo,List.length_cons,List.length_nil,Nat.zero_add,Nat.div_one,List.mem_singleton]
  exact ⟨by decide,by omega,fun _ eq => eq ▸ price⟩

/-- A consequence of clipping, not an anonymity claim. At the numerical
level every positive net value in the affordable interval is encodable. -/
theorem same_shape_solo {fee : Nat} (fits : fee + 73 ≤ room v) :
    let n := room v - fee
    Packing.packed (Packing.single ((Uniform.placesFor n).map Classic.Place.top)) = 8728 ∧
    ∀ x, (0 < x ∧ Classic.Encodes (Uniform.placesFor n) (x-1)) ↔
      0 < x ∧ x+fee ≤ room v := by
  have limit := room_cap v
  exact ⟨(Packing.uniform_bytes (n := room v-fee) (by omega) (by omega)).1,
    fun _ => Uniform.one_column fits limit⟩

end Renewal
