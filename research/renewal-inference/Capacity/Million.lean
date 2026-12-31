import Capacity.Rollover

/-! A large private receipt passed across twelve horizons. A projection
to closing notices and the ring records being read. Intervening fees
net out of the public total. Availability of these catalogs, maturity,
authenticated records, exact funding, and confirmation are assumptions. -/
namespace Renewal.Capacity.Million
open Xad Rollover Reservation

def million : Nat := 10000000000
def initial : Nat := 15000000000
def limit (k : Nat) := initial - 2*k

/-- Heights are per strand. The seventh period is followed by the
fourth in the finite height representation. -/
def day (k : Nat) := (if k < 6 then k+2 else 4 + (k-6)%4) * period

def prior : Nat → Nat
  | 0 => period * 264000
  | k+1 => period * subsidy (day k) + limit k

def passive : Table :=
  (List.range 15).map fun i => ⟨i+1,⟨1,6000⟩⟩

def catalog (k : Nat) : Table := ⟨0,⟨1,limit k⟩⟩ :: passive

def before (k : Nat) : Book :=
  ⟨⟨day k - 1,prior k,(period-1)*subsidy (day k)⟩,false,
   ⟨catalog k,16⟩,vacant⟩

/-- Slot zero denotes a different output in each new period. -/
def notice (k : Nat) : Notice :=
  ⟨day k,[.cross [⟨List.range 16,0,2,none⟩]],[⟨16,subsidy (day k)+2⟩],[],0⟩

def conditions (k : Nat) :=
  Check (before k) (notice k) 0 ∧
  reserved (before k) (notice k) = limit k ∧
  (lookup 0 (catalog k)).hi = limit k ∧
  (row (catalog k) (List.range 16)).hi = limit k ∧
  (row (catalog k) ((List.range 15).map (·+1))).hi = 6000 ∧
  (post (before k) (notice k)).pools.prior = prior (k+1) ∧
  (lookup 0 (post (before k) (notice k)).prior.table).hi = limit (k+1) ∧
  (post (before k) (notice k)).pools.current = 0 ∧
  nextHeight (day k) + (period-1) = day (k+1) ∧
  initial ≤ (snapshot (before k) (notice k) 0 (some (prior k))).room

instance (k) : Decidable (conditions k) := by unfold conditions; infer_instance

theorem closing_checks :
    (List.range 12).all (fun k => decide (conditions k)) = true := by decide

theorem closing {k : Nat} (window : k < 12) : conditions k :=
  of_decide_eq_true (List.all_eq_true.mp closing_checks k (List.mem_range.mpr window))

def path : List Hop := List.replicate 12 ⟨2,6000,initial⟩

theorem public_path : Valid initial path ∧ total Hop.fee path = 24 ∧
    lastLimit initial path = 14999999976 := by
  simp [Valid,path,List.replicate,Hop.valid,Hop.next,Hop.charge,initial,lastLimit]
  decide

theorem alternative_starts (x : Nat) :
    (∃ change final, V15.Split (initial+1) 1 x change ∧ Pays initial x path final) ↔
      25 ≤ x ∧ x ≤ 14999999999 := by
  have ⟨ok,fees,_⟩ := public_path
  constructor
  · rintro ⟨change,final,split,paid⟩
    have := (paid_iff ok).mp paid
    unfold V15.Split initial at split
    omega
  · intro range
    refine ⟨initial-x,x-24,?_,(paid_iff ok).mpr ?_⟩
    · unfold V15.Split initial; omega
    · unfold initial; omega

theorem million_after_twelve :
    Pays initial million path 9999999976 ∧
    lastLimit initial path - 9999999976 = 5000000000 ∧
    prior 12 = 17073599978 := by
  obtain ⟨valid,fees,last⟩ := public_path
  rw [paid_iff valid,fees,last]
  decide

/-- A common sequence of checked public closing notices. The one-time
IDs and the intervening masters are outside this compressed projection. -/
theorem linked {k : Nat} (later : k+1 < 12) :
    let w := post (before k) (notice k)
    Check (before k) (notice k) 0 ∧
    w.pools.prior = (before (k+1)).pools.prior ∧
    (lookup 0 w.prior.table).hi = (lookup 0 (before (k+1)).prior.table).hi ∧
    nextHeight w.pools.tip + (period-1) = (notice (k+1)).height := by
  obtain ⟨ok,_,_,_,_,budget,out,_,advance,_⟩ := closing (k := k) (by omega)
  have incoming := (closing later).2.2.1
  have sealed : (header (before k) (notice k)).seal := by
    change day k % period = 0
    simp [day]
  have tip : (post (before k) (notice k)).pools.tip = day k := by
    simp only [post,finish,if_pos sealed]
    rfl
  dsimp only
  rw [tip]
  exact ⟨ok,budget,out.trans incoming.symm,advance⟩

theorem repeated {x k : Nat} (lo : 25 ≤ x) (hi : x < initial) (window : k < 12) :
    let charge := reserved (before k) (notice k)
    let gross := x-2*k
    Check (before k) (notice k) 0 ∧
    (snapshot (before k) (notice k) 0 (some (prior k))).fits charge ∧
    2 < gross ∧ gross ≤ charge ∧
    gross-2 = x-2*(k+1) ∧ gross-2 ≤ limit (k+1) ∧
    charge - gross = initial - x ∧
    period * subsidy (day k) + gross ≤ prior (k+1) := by
  obtain ⟨ok,res,_,_,_,_,_,_,_,room⟩ := closing window
  dsimp only
  rw [res,positive_gate (show 0 < limit k by unfold limit initial; omega),prior]
  refine ⟨ok,?_⟩
  unfold limit
  omega

/-- All starts in this interval pay a one-atom split fee with positive
change and the same twelve renewal fees. All pass the same projected
closing checks, even for an observer who already knows the real path. -/
theorem family (x : Nat) :
    (∃ change final, V15.Split (initial+1) 1 x change ∧ Pays initial x path final ∧
      ∀ k < 12, Check (before k) (notice k) 0 ∧
        x-2*k ≤ reserved (before k) (notice k) ∧
        0 < x-2*(k+1) ∧ x-2*(k+1) ≤ limit (k+1)) ↔
      25 ≤ x ∧ x ≤ 14999999999 := by
  constructor
  · rintro ⟨change,final,split,paid,_⟩
    exact (alternative_starts x).mp ⟨change,final,split,paid⟩
  · intro range
    obtain ⟨change,final,split,paid⟩ := (alternative_starts x).mpr range
    refine ⟨change,final,split,paid,?_⟩
    intro k window
    have hi : x < initial := by unfold initial; omega
    obtain ⟨ok,_,_,bounded,move,small,_,_⟩ := repeated range.1 hi window
    exact ⟨ok,bounded,by omega,by omega⟩

/-- Even with an initial estimate between 900k and 1.1M XAD, every
atom in that interval remains possible after the common twelve fees. -/
theorem prior_knowledge (y : Nat) :
    (∃ x, 9000000000 ≤ x ∧ x ≤ 11000000000 ∧ Pays initial x path y) ↔
      8999999976 ≤ y ∧ y ≤ 10999999976 := by
  obtain ⟨valid,fees,_⟩ := public_path
  rw [possible_end valid,fees]
  unfold initial
  omega

/-- Sole large candidate versus sixteen large candidates. Both have
the same public maximum. This compares two different public catalogs. -/
def broad (k : Nat) : Table := (List.range 16).map (fun i => ⟨i,⟨1,limit k⟩⟩)

def comparison (k : Nat) : Prop :=
  candidates (catalog k) (List.range 16) 10000 = [0] ∧
  candidates (broad k) (List.range 16) 10000 = List.range 16 ∧
  (row (broad k) (List.range 16)).hi = limit k ∧
  Check {before k with prior := ⟨broad k,16⟩} (notice k) 0 ∧
  reserved {before k with prior := ⟨broad k,16⟩} (notice k) = limit k

instance (k) : Decidable (comparison k) := by unfold comparison; infer_instance

theorem same_reservation :
    (List.range 12).all (fun k => decide (comparison k)) = true := by decide

/-- Side information of just one XAD is enough to identify the real
source in this deliberately unbalanced catalog. -/
theorem known_floor {k i x : Nat} (window : k < 12) (mem : i ∈ List.range 16)
    (bound : x ≤ (lookup i (catalog k)).hi) (known : 10000 ≤ x) : i = 0 := by
  have c := of_decide_eq_true (List.all_eq_true.mp same_reservation k
    (List.mem_range.mpr window))
  exact sole_candidate mem bound known c.1

end Renewal.Capacity.Million
