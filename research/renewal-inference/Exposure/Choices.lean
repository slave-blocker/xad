import Exposure.Selections

/-! Every ordered pair of distinct positions in the example admits
two separate, exact, funded payments in the reference ledger. -/
namespace Renewal.Exposure.Example
open Xad Families


def payment := Selections.payment amount
def block := Selections.block amount
def afterFirst := Selections.afterFirst amount
def afterPair := Selections.afterPair amount

variable {i j q : Nat}

theorem choices (hq : 2^254 ≤ q) (hi : i < 16) (hj : j < 16) (distinct : i ≠ j) :
    Describes parent (payment 1 i).payments [sheet 1] ∧
    Describes (afterFirst i) (payment 2 j).payments [sheet 2] ∧
    Run q unrestricted parent [(block parent 1 i,0),(block (afterFirst i) 2 j,0)] (afterPair i j) ∧
    Valid pivot final (afterPair i j) := by
  exact Selections.choices amount hq aligned ((keep (p := pivot) (z := root) first_ok).1)
    saved.2.1 (by intro a _; unfold amount capacity; split <;> decide) hi hj distinct

/-- The inferred interval attains both endpoints with actual funded
choices. No sound numerical estimate from this data can be narrower. -/
theorem sharp (hq : 2^254 ≤ q) {u : Range}
    (correct : ∀ i j, i < 16 → j < 16 → i ≠ j →
      Valid pivot final (afterPair i j) → u.Has (afterPair i j).pools.stock) :
    (estimate pivot mid.book mid.tape (event 2)).Within u := by
  have lo := (correct 1 2 (by decide) (by decide) (by decide)
    (choices hq (by decide) (by decide) (by decide)).2.2.2).1
  have hi := (correct 1 0 (by decide) (by decide) (by decide)
    (choices hq (by decide) (by decide) (by decide)).2.2.2).2
  rw [figures.2]
  rw [show (afterPair 1 2).pools.stock = retainedLimit-13500 by decide] at lo
  rw [show (afterPair 1 0).pools.stock = retainedLimit by decide] at hi
  exact ⟨lo,hi⟩

end Renewal.Exposure.Example
