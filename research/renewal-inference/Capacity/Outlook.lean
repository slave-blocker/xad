import Capacity.Cases
import Capacity.Branching
import Capacity.Million

/-! A future ceiling for one continuing branch of the paid ledger.
Distinguish a bad draw, a temporary maturity hold, and a shortage that
cannot clear before the next seal. No assumptions on future fees, other
renewals or checkpoint awards besides the checked burn-free transitions. -/
namespace Renewal.Capacity.Outlook
open Xad Reservation
open OrdinalSerial (due)

def pending (tip : Nat) := subsidy (nextHeight tip) + due (nextHeight tip)

def committed (v : Book) := v.pools.current + pending v.pools.tip

/-- Drop current maturity holds and assume no more awards or competing
reservations. This overestimates room in any remaining candidate. -/
def best (v : Book) :=
  min v.pools.prior (retainedLimit - committed v)

/-- All masters before the candidate. A reorganization that replaces
an earlier master changes the starting state of this relation. -/
inductive Later (start : Book) : Book → Nat → Nat → Prop
  | here : Later start start 0 0
  | next {v b e d p} (previous : Later start v d p)
      (ok : Check v b e) (clean : b.burn = 0) (inside : ¬(header v b).seal) :
      Later start (post v b) (d + reserved v b) (p + b.extra)

variable {start v : Book} {b : Notice} {e d p lock used cost : Nat} {mature : Option Nat}

theorem one_step (ok : Check v b e) (clean : b.burn = 0)
    (inside : ¬(header v b).seal) :
    (post v b).pools.prior + reserved v b = v.pools.prior ∧
    committed (post v b) = committed v + reserved v b + b.extra ∧
    (post v b).prior.table = v.prior.table := by
  have height : b.height = nextHeight v.pools.tip := ok.2.1.1
  have enough : reserved v b ≤ v.pools.prior := ok.2.1.2.2.2.2.2.1
  simp only [committed,post,finish,if_neg inside,oldAfter,Book.tape]
  change v.pools.prior - reserved v b + reserved v b = v.pools.prior ∧
    v.pools.current + reserved v b + (subsidy b.height + b.extra) - b.burn +
      pending b.height = v.pools.current + pending v.pools.tip + reserved v b + b.extra ∧ _
  have dueNext : pending b.height = due b.height :=
    pending_step (show b.height % period ≠ 0 from inside)
  have before : pending v.pools.tip = subsidy b.height + due b.height := by rw [height]; rfl
  rw [dueNext,before]
  exact ⟨by omega,by omega,True.intro⟩

theorem later_totals (run : Later start v d p) :
    v.pools.prior + d = start.pools.prior ∧
    committed v = committed start + d + p ∧ v.prior.table = start.prior.table := by
  induction run with
  | here => simp
  | next _ ok clean inside ih =>
    obtain ⟨old,now,records⟩ := one_step ok clean inside
    exact ⟨by omega,by omega,records.trans ih.2.2⟩

theorem remaining (run : Later start v d p) :
    best v = min (start.pools.prior - d) (retainedLimit - (committed start + d + p)) ∧
    best v ≤ best start - d := by
  have := later_totals run
  unfold best
  omega

theorem candidate_bound (height : b.height = nextHeight v.pools.tip) :
    (snapshot v b lock mature).room ≤ best v := by
  simp only [snapshot,Context.room,best,committed,pending,height]
  omega

theorem future_bound (run : Later start v d p) (height : b.height = nextHeight v.pools.tip) :
    (snapshot v b lock mature).room - used ≤ best start - d - used := by
  have le := candidate_bound (lock := lock) (mature := mature) height
  have upper := (remaining run).2
  omega

/-- A fixed old slot cannot escape its own priced upper bound, even if
the other fifteen IDs, chosen master, and checkpoint award can change. -/
theorem owner_blocked {i : Nat} {ids : List Nat}
    (high : best start < (lookup i start.prior.table).hi)
    (run : Later start v d p) (height : b.height = nextHeight v.pools.tip)
    (member : i ∈ ids) :
    ¬(snapshot v b lock mature).fits (used + (row v.prior.table ids).hi) := by
  have le : (lookup i v.prior.table).hi ≤ (row v.prior.table ids).hi := by
    simpa [slotPrice,ringPrice,cutAmount] using member_bound (g := 0) (t := v.prior.table) member
  have old := (later_totals run).2.2
  rw [← old] at high
  have upper := future_bound (lock := lock) (mature := mature) (used := used) run height
  rw [additional_gate (by omega : 0 < (row v.prior.table ids).hi)]
  omega

/-- In a quiet continuation with no awards, once everything is
released this bound is exact for the room test. -/
theorem quiet_release (run : Later start v 0 0)
    (height : b.height = nextHeight v.pools.tip) (quiet : b.extra = 0)
    (released : v.pools.prior ≤ mature.getD 0) :
    (snapshot v b 0 mature).room = best start := by
  have eq := (remaining run).1
  have same : best v = best start := by simpa [best] using eq
  rw [←same]
  simp only [snapshot,Context.room,best,committed,pending,height,quiet]
  omega

theorem fits_after_release (run : Later start v 0 0)
    (height : b.height = nextHeight v.pools.tip) (quiet : b.extra = 0)
    (released : v.pools.prior ≤ mature.getD 0) (positive : 0 < cost) :
    (snapshot v b 0 mature).fits cost ↔ cost ≤ best start := by
  rw [positive_gate positive,quiet_release run height quiet released]

/-- Include every prior-period position that could be eligible later.
This predicate deliberately ignores the wallet's preference for peers
of the same kind and all remaining locks. -/
def enough (r : Roster) (budget : Nat) :=
  r.safe budget r.real = true ∧
    15 ≤ (r.same.filter (r.safe budget)).length + (r.other.filter (r.safe budget)).length

theorem monotone {r : Roster} {a b : Nat} (le : a ≤ b) (ready : enough r a) :
    enough r b := by
  have good : ∀ i, r.safe a i = true → r.safe b i = true := by
    intro i
    simp only [Roster.safe,decide_eq_true_eq]
    exact fun h => Nat.le_trans h le
  have grows : ∀ xs : List Nat, (xs.filter (r.safe a)).length ≤
      (xs.filter (r.safe b)).length := by
    intro xs
    induction xs with
    | nil => simp
    | cons i xs ih =>
      by_cases yes : r.safe a i = true
      · simp [yes,good i yes,ih]
      · rw [List.filter_cons_of_neg yes,List.filter_cons]
        split
        · rw [List.length_cons]; omega
        · exact ih
  exact ⟨good _ ready.1,Nat.le_trans ready.2 (Nat.add_le_add (grows r.same) (grows r.other))⟩

theorem full_catalog_blocked {r : Roster} (valid : r.Valid)
    (short : ¬enough r (best start)) (run : Later start v d p)
    (height : b.height = nextHeight v.pools.tip) :
    ¬r.anyRing (snapshot v b lock mature) used := by
  intro fits
  have upper := future_bound (lock := lock) (mature := mature) (used := used) run height
  exact short (monotone (by omega : (snapshot v b lock mature).room - used ≤ best start)
    ((Roster.any_iff valid).mp fits))

theorem all_released {r : Roster} (valid : r.Valid) (run : Later start v 0 0)
    (height : b.height = nextHeight v.pools.tip) (quiet : b.extra = 0)
    (released : v.pools.prior ≤ mature.getD 0) :
    r.anyRing (snapshot v b 0 mature) 0 ↔ enough r (best start) := by
  rw [Roster.any_iff valid,quiet_release run height quiet released,Nat.sub_zero]
  rfl

/-- A fixed mature roster with one oversized decoy. -/
def unlucky : Roster :=
  ⟨0,Million.catalog 0 ++ [⟨16,⟨1,18000000000⟩⟩],0,(List.range 16).map (·+1),[],17,2⟩

theorem unlucky_valid : unlucky.Valid := by
  refine ⟨by decide,List.all_eq_true.mp ?_,by decide,by decide⟩
  decide

theorem one_in_sixteen :
    unlucky.numerator Million.initial = 1 ∧ unlucky.denominator = 16 := by decide

/-- A synthetic transition with one remaining immature tail subsidy,
followed by a candidate at which it has matured. -/
def parent (previous : Nat) : Book :=
  ⟨⟨3*period+58,previous,58*6000⟩,false,⟨Million.catalog 0,16⟩,vacant⟩

def quietMaster : Notice := ⟨3*period+59,[],[⟨16,6000⟩],[],0⟩

def nextMaster : Notice := { Million.notice 0 with height := 3*period+60, miner := [⟨17,6002⟩] }

def releasedBook := post (parent Million.initial) quietMaster

theorem delayed :
    Later (parent Million.initial) releasedBook 0 0 ∧
    ¬(snapshot (parent Million.initial) quietMaster 6000 (some (Million.initial - 6000))).fits
      Million.initial ∧
    (snapshot releasedBook nextMaster 0 (some Million.initial)).fits Million.initial ∧
    Check releasedBook nextMaster 0 ∧ reserved releasedBook nextMaster = Million.initial := by
  refine ⟨Later.next (v := parent Million.initial) (b := quietMaster) (e := 0)
    Later.here (by decide) (by decide) (by decide),?_⟩
  rw [positive_gate (by decide : 0 < Million.initial),positive_gate (by decide : 0 < Million.initial)]
  decide

/-- Two outputs from a single split, with no price conversion. Each
inherits the full 1.5M XAD after-fee group limit. -/
def siblings : Branching.Transfer :=
  ⟨[⟨15000000001,15000000001⟩],[10000000000,5000000000],1,Million.initial⟩

def sharedBook : Book :=
  ⟨⟨3*period+59,27000000000,59*6000⟩,false,
   ⟨(List.range 16).map (fun i => ⟨i,⟨1,if i < 2 then Million.initial else 6000⟩⟩),16⟩,vacant⟩

def depleted := post sharedBook nextMaster

theorem sibling_values :
    siblings.Funded ∧
    Branching.money siblings.issued = Million.initial ∧
    Branching.limits siblings.issued = 30000000000 ∧
    (lookup 0 sharedBook.prior.table).hi = Million.initial ∧
    (lookup 1 sharedBook.prior.table).hi = Million.initial ∧
    Branching.money siblings.issued ≤ sharedBook.pools.prior ∧
    sharedBook.pools.prior < Branching.limits siblings.issued := by
  refine ⟨⟨by decide,by decide,by decide,by decide,by decide,by decide⟩,?_⟩
  decide

/-- Either source can pay the same public reservation. The numerical
notice is the same. Its two possible signers would have different
private payments. One import leaves 1.2M of unallocated backing. -/
theorem first_renewal :
    Check sharedBook nextMaster 0 ∧
    (snapshot sharedBook nextMaster 0 (some 27000000000)).fits Million.initial ∧
    reserved sharedBook nextMaster = Million.initial ∧
    Later sharedBook depleted Million.initial 0 ∧
    depleted.pools.prior = 12000000000 ∧ best depleted = 12000000000 := by
  have ok : Check sharedBook nextMaster 0 := by decide
  have one : Later sharedBook depleted (0 + reserved sharedBook nextMaster) (0 + nextMaster.extra) :=
    .next .here ok (by decide) (by decide)
  rw [show 0 + reserved sharedBook nextMaster = Million.initial by decide] at one
  rw [positive_gate (by decide : 0 < Million.initial)]
  exact ⟨ok,by decide,by decide,one,by decide⟩

/-- After either renewal, even an entirely different ring for the other
sibling cannot fit on any burn-free continuation through this window. -/
theorem hard_shortage {i : Nat} {ids : List Nat} (sibling : i = 0 ∨ i = 1) (member : i ∈ ids)
    (run : Later depleted v d p) (height : b.height = nextHeight v.pools.tip) :
    ¬(snapshot v b lock mature).fits (used + (row v.prior.table ids).hi) := by
  have high : best depleted < (lookup i depleted.prior.table).hi := by
    have old := (later_totals first_renewal.2.2.2.1).2.2
    rw [old,first_renewal.2.2.2.2.2]
    rcases sibling with rfl | rfl <;> decide
  exact owner_blocked high run height member

end Renewal.Capacity.Outlook
