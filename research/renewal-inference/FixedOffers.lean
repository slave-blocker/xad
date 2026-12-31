import Offers

/-! In a fixed public offer policy the wallet need only know the parent,
the maximum checkpoint payment being reserved and a public lane count.
The rule prices the existing sheets without a sender-selected band. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame due)

structure Offer where
  allowance : Nat
  lanes : Nat
  deriving DecidableEq, Repr

def Offer.limit (policy : Offer) (v : Tape) :=
  (room v - policy.allowance) / policy.lanes

def RenewalInput.set (limit : Option Nat) (a : RenewalInput) := {a with offer := limit}

def Sheet.set (limit : Option Nat) : Sheet → Sheet
  | .standard rows dest fee burn => .standard rows dest fee burn
  | .cross ps => .cross (ps.map (RenewalInput.set limit))

def assign (limit : Option Nat) (ss : List Sheet) := ss.map (Sheet.set limit)

theorem assign_overwrite (a b : Option Nat) (ss : List Sheet) :
    assign a (assign b ss) = assign a ss := by
  unfold assign
  rw [List.map_map]
  apply List.map_congr_left
  intro s _
  cases s with
  | standard => rfl
  | cross ps => simp only [Function.comp_apply,Sheet.set,List.map_map]; rfl

theorem assigned (limit : Option Nat) (ss : List Sheet) :
    members (assign limit ss) = (members ss).map (RenewalInput.set limit) := by
  induction ss with
  | nil => rfl
  | cons s ss ih =>
    cases s <;> simp only [assign,List.map_cons,Sheet.set,members,List.map_append] at *
    · exact ih
    · rw [ih]

/-- Both the no-quote mode and a fixed offer are computable after
removing *every* sender-selected width. The policy must itself be public. -/
theorem recompute {ss : List Sheet} {a : Option Nat} (fixed : assign a ss = ss) :
    assign a (assign none ss) = ss := by rw [assign_overwrite,fixed]

theorem unquoted_fixed {ss : List Sheet} (plain : ss.all Sheet.unquoted = true) :
    assign none ss = ss := by
  have each := List.all_eq_true.mp plain
  unfold assign
  conv => rhs; rw [← List.map_id ss]
  apply List.map_congr_left
  intro s mem
  have h := each s mem
  cases s with
  | standard => rfl
  | cross ps =>
    change Sheet.cross (ps.map (RenewalInput.set none)) = Sheet.cross ps
    congr 1
    conv => rhs; rw [← List.map_id ps]
    apply List.map_congr_left
    intro a ha
    have no := List.all_eq_true.mp h a ha
    cases a with
    | mk r d fee opt =>
      cases opt <;> simp_all only [RenewalInput.set,Option.isNone, Bool.false_eq_true, id_eq]

structure Fits (offer : Offer) (v : Tape) (b : Notice) : Prop where
  award : b.extra ≤ offer.allowance
  count : (members b.sheets).length ≤ offer.lanes
  positive : 0 < offer.lanes
  enough : offer.allowance + offer.lanes ≤ room v
  common : assign (some (offer.limit v)) b.sheets = b.sheets

theorem offered_limit {v b policy} (fit : Fits policy v b) :
    (incoming v.prior.table b.sheets).hi + b.extra ≤ room v := by
  have all : ∀ a ∈ members b.sheets, a.offer = some (policy.limit v) := by
    intro a ha
    rw [← fit.common,assigned] at ha
    obtain ⟨p,_,rfl⟩ := List.mem_map.mp ha
    rfl
  have h := sumInputs_cap (t := v.prior.table) all
  have up := Nat.le_trans h (Nat.mul_le_mul_right _ fit.count)
  have cut := Nat.le_trans up (Nat.mul_div_le (room v - policy.allowance) policy.lanes)
  rw [member_total]
  have budget := fit.enough
  have payment := fit.award
  omega

theorem fits_with_award {v b policy} (height : b.height = nextHeight v.tip)
    (fit : Fits policy v b) :
    (byRows v b).hi + due b.height ≤ retainedLimit := by
  have roomBound := offered_limit fit
  have pos := Nat.lt_of_lt_of_le (Nat.lt_of_lt_of_le fit.positive (Nat.le_add_left _ _))
    fit.enough
  have safe := (quote_exact pos).mp (Nat.le_refl _) _ roomBound
  simp only [byRows,Range.flow,Range.add,Notice.issuance,height]
  unfold base at safe
  omega

theorem fixed_accepted {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
    {q : Nat} {m : Encoding F q} {v : Tape} {s : State} {f : Frame F} {ss p policy e}
    (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (schedule : Scheduled v f e) (fit : Fits policy v (notice f ss)) :
    Audit p v (notice f ss) e :=
  room_suffices hq tr h schedule (fits_with_award schedule.height fit)

theorem base_inside {v : Tape} (within : v.tip % period ≠ 0) :
    base v = v.current.hi + due v.tip := by
  rw [base,Nat.add_assoc,due_moves within]

/-- Award-free ordinary activity (even burns) cannot reduce the
remaining numerical room within a period. Any earlier proof still
needs to be valid for its signed context. -/
theorem quiet_room {v : Tape} {b : Notice} (height : b.height = nextHeight v.tip)
    (before : v.tip % period ≠ 0) (after : b.height % period ≠ 0)
    (ordinary : total Sheet.old b.sheets = 0) (noExtra : b.extra = 0) :
    room v ≤ room (install v b) := by
  have no : b.seal ≠ true := fun h => after (of_decide_eq_true h)
  have inside : (install v b).tip % period ≠ 0 := by rw [installed_tip]; exact after
  have moves := due_moves before
  rw [← height] at moves
  have bound : (gross v b).hi ≤ (byRows v b).hi := Nat.min_le_left _ _
  simp only [byRows,no_imports _ ordinary,Notice.issuance,noExtra,Range.add,Range.flow,
    Range.exact,Nat.add_zero] at bound
  rw [room,room,base_inside before,base_inside inside,installed_tip]
  simp only [install,if_neg no]
  omega

end Renewal
