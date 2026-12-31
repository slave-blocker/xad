import Exposure.History

/-! A synthetic tracked parent with two independent solo renewals in
successive masters. Both use a ring of 16 with one large candidate.
A second large output exists but is outside both rings. -/
namespace Renewal.Exposure.Example
open Xad Families
open OrdinalSerial (materialize)

def pivot := 16500
def amount (i : Nat) := if i = 0 then 30000 else 16500
def source (i : Nat) := coin 0 i (amount i)
def ring := (List.range 16).map source
def prior := ring ++ [coin 0 16 30000]
def current := retainedLimit - 2*264000 - 46500
def now := [coin 1 8000000 current]
def parent : State := ⟨⟨2*period-2,value prior,current⟩,⟨prior,prior⟩,⟨now,now⟩,[],[]⟩
def view : Tape := ⟨2*period-2,.exact (value prior+current),.exact current,
  ⟨prior.map reward,prior.length⟩,⟨now.map reward,now.length⟩,.exact 0⟩
def root := resume view
def row (d : Nat) : RenewalInput := ⟨List.range 16,7000000+d,2,none⟩
def sheet (d : Nat) := Sheet.cross [row d]
def event (d : Nat) : Notice :=
  ⟨2*period-2+d,[sheet d],(Availability.mint (period-2+d) 1).map rewardView,[],0⟩
def mid := next .strict pivot root (event 1)
def final := next .strict pivot mid (event 2)

theorem aligned : Valid pivot root parent := by
  apply start_valid
  have all : Sound parent :=
    ⟨by unfold Pools.valid; decide,fun _ h => .inl h,fun _ h => .inl h,
     Nat.le_refl _,Nat.le_refl _⟩
  exact ⟨all,rfl,Range.point _,Range.point _,
    ⟨rewards _,List.Sublist.refl _,rfl⟩,⟨rewards _,List.Sublist.refl _,rfl⟩,
    by rw [show parent.pools.prior - value parent.prior.left = 0 from Nat.sub_self _]
       exact Range.point _,rfl⟩

theorem first_ok : Audit .strict view (event 1) 0 := by decide

theorem basic :
    (gross view (event 1)) = ⟨retainedLimit-294000,retainedLimit-280500⟩ ∧
    mid.tape = install view (event 1) := by
  exact ⟨by decide,(keep (p := pivot) (z := root) first_ok).2⟩

theorem figures :
    gross mid.tape (event 2) = ⟨retainedLimit-13500,retainedLimit+13500⟩ ∧
    estimate pivot mid.book mid.tape (event 2) = ⟨retainedLimit-13500,retainedLimit⟩ := by
  decide

theorem saved :
    (∀ policy, Renewal.check policy mid.tape (event 2) 0 = none) ∧
    Approved .strict pivot mid (event 2) 0 ∧
    replay .strict pivot root [(event 1,0),(event 2,0)] = some final := by
  obtain ⟨a,_⟩ := figures
  have right : Approved .strict pivot mid (event 2) 0 := by decide
  refine ⟨?_,right,?_⟩
  · intro policy
    have denied : ¬ Audit policy mid.tape (event 2) 0 := by
      rintro ⟨_,_,_,_,_,_,_,_,_,test,_⟩
      rw [a] at test
      rcases test with exact | fits | larger
      · exact (by decide : retainedLimit-13500 ≠ retainedLimit+13500) exact
      · have : retainedLimit+13500 ≤ retainedLimit := Nat.le_trans (Nat.le_add_right _ _) fits
        exact (by decide : ¬retainedLimit+13500 ≤ retainedLimit) this
      · exact (by decide : ¬retainedLimit < retainedLimit-13500) larger.2.2.1
    rw [Renewal.check,if_neg denied]
  · have left := (keep (p := pivot) (z := root) first_ok).1
    rw [replay,check,if_pos left,Option.some_bind]
    change replay .strict pivot mid [(event 2,0)] = _
    rw [replay,check,if_pos right]; rfl

end Renewal.Exposure.Example
