import Exposure.Choices

/-! Replace the example's exact public source amounts with broad
per-output intervals. The public parent is synthetic. No earlier
history, transcript indistinguishability or probability is assumed. -/
namespace Renewal.Exposure.Hidden
open Xad Families
open Selections
open Example (amount pivot now current sheet event)

def entries := (List.range 16).map (fun i => Record.mk i ⟨3,amount i⟩) ++
  [reward (coin 0 16 30000)]
def view : Tape := ⟨2*period-2,⟨current,current+307500⟩,.exact current,
  ⟨entries,17⟩,⟨now.map reward,1⟩,.exact 0⟩
def root := resume view
def mid := next .strict pivot root (event 1)
def final := next .strict pivot mid (event 2)

def Suitable (n : Nat → Nat) := ∀ i, i < 16 → 3 ≤ n i ∧ n i ≤ amount i

theorem records {n : Nat → Nat} (ok : Suitable n) :
    Aligned entries (prior n) ∧ value (prior n) ≤ 307500 := by
  have work : ∀ is : List Nat, (∀ i ∈ is, i < 16) →
      Aligned (is.map fun i => Record.mk i ⟨3,amount i⟩) (is.map (source n)) ∧
        value (is.map (source n)) ≤ total amount is := by
    intro is
    induction is with
    | nil => intro _; exact ⟨.nil,Nat.le_refl _⟩
    | cons i is ih =>
      intro inside
      have range := ok i (inside i (by simp))
      obtain ⟨tail,cap⟩ := ih (fun j h => inside j (by simp [h]))
      exact ⟨.cons rfl range tail,Nat.add_le_add range.2 cap⟩
  obtain ⟨all,cap⟩ := work _ (fun i hi => List.mem_range.mp hi)
  refine ⟨all.append (.cons rfl (Range.point _) .nil),?_⟩
  simp only [prior,Selections.ring,value,total_append] at *
  exact Nat.le_trans (Nat.add_le_add_right cap _) (by decide)

theorem synthetic (coins : List Coin) (t : Table) (k h m : Nat)
    (table : Aligned t coins) (cap : value coins ≤ k)
    (lo : period ≤ h) (hi : h ≤ 7*period) (enough : k+m+miningReserve h ≤ capacity) :
    let cs := [coin 1 8000000 m]
    let s : State := ⟨⟨h,value coins,m⟩,⟨coins,coins⟩,⟨cs,cs⟩,[],[]⟩
    let v : Tape := ⟨h,⟨m,m+k⟩,.exact m,⟨t,t.length⟩,⟨cs.map reward,1⟩,.exact 0⟩
    Valid pivot (resume v) s := by
  intro cs s v
  have all : Sound s :=
    ⟨⟨hi,Nat.le_trans (Nat.add_le_add_right (Nat.add_le_add_right cap m) _) enough,
      fun lt => False.elim (Nat.not_lt_of_ge lo lt)⟩,
      fun _ h => .inl h,fun _ h => .inl h,Nat.le_refl _,Nat.le_refl _⟩
  apply start_valid
  refine ⟨all,rfl,?_,Range.point _,⟨table,List.Sublist.refl _,table.length⟩,
    ⟨rewards _,List.Sublist.refl _,rfl⟩,?_,rfl⟩
  · change m ≤ value coins + m ∧ value coins + m ≤ m+k
    omega
  · change (Range.exact 0).Has (value coins-value coins)
    rw [Nat.sub_self]; exact Range.point _

theorem tracked {n : Nat → Nat} (ok : Suitable n) : Valid pivot root (parent n) :=
  synthetic (prior n) entries 307500 (2*period-2) current (records ok).1 (records ok).2
    (by decide) (by decide) (by decide)

theorem comparison :
    gross mid.tape (event 2) = ⟨retainedLimit-46494,retainedLimit+13500⟩ ∧
    estimate pivot mid.book mid.tape (event 2) = ⟨retainedLimit-46494,retainedLimit⟩ ∧
    ¬ Audit .strict mid.tape (event 2) 0 ∧
    Approved .strict pivot root (event 1) 0 ∧ Approved .strict pivot mid (event 2) 0 := by
  decide

/-- All distinct pairs of positions and all pairs of independently
chosen private amounts in the indicated intervals. The same two public
notices and the same public state work in every case. -/
theorem hidden_pair {q i j x y : Nat} (hq : 2^254 ≤ q) (hi : i < 16) (hj : j < 16)
    (diff : i ≠ j) (left : 3 ≤ x ∧ x ≤ amount i) (right : 3 ≤ y ∧ y ≤ amount j) :
    ∃ n, Suitable n ∧ n i = x ∧ n j = y ∧ Valid pivot root (parent n) ∧
      Describes (parent n) (payment n 1 i).payments [sheet 1] ∧
      Describes (afterFirst n i) (payment n 2 j).payments [sheet 2] ∧
      Run q unrestricted (parent n) [(block n (parent n) 1 i,0),
        (block n (afterFirst n i) 2 j,0)] (afterPair n i j) ∧
      Valid pivot final (afterPair n i j) := by
  let n := fun a => if a = i then x else if a = j then y else 3
  have suit : Suitable n := by
    intro a _
    by_cases first : a = i
    · subst a; simpa [n] using left
    by_cases second : a = j
    · subst a; simpa [n,first] using right
    simp only [n,if_neg first,if_neg second,amount]; split <;> decide
  have good := tracked suit
  obtain ⟨one,two⟩ := comparison.2.2.2
  have size : ∀ a, a < 16 → 3 ≤ n a ∧ n a ≤ capacity := by
    intro a ha
    exact ⟨(suit a ha).1,Nat.le_trans (suit a ha).2 (by unfold amount; split <;> decide)⟩
  exact ⟨n,suit,by simp [n],by simp [n,Ne.symm diff],good,
    choices n hq good one two size hi hj diff⟩

end Renewal.Exposure.Hidden
