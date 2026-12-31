import Uniform
import Endpoint

/-! Arithmetic of the v14 one-input selector and packed range fields.
The digit shape specifies the point kinds. It says nothing about the
cryptographic distribution of the points or their generation time. -/
namespace Renewal.Packing
open Xad Xad.Classic Renewal.Uniform

def g1 (n : Nat) := List.replicate n 55
def g2 (n : Nat) := (List.replicate n [55,27]).join

def selector := g1 7 ++ g2 8 ++ (List.replicate 15 (g2 1 ++ g1 1)).join ++
  g1 1 ++ g2 4 ++ g1 4

def position (top : Nat) :=
  if top = 1 then g1 1 ++ g2 1 else g1 2 ++ g2 2

def column (tops : List Nat) := (tops.map position).join ++ g2 1
def fields (tops : List Nat) (cols : Nat) :=
  g2 2 ++ g1 6 ++ (List.replicate cols (column tops)).join

def widthAux : Nat → Nat → Nat
  | 0, _ => 0
  | fuel+1, x => if x = 0 then 0 else widthAux fuel (x/256) + 1

def width (heads : List Nat) := widthAux 16 (heads.foldl Nat.mul 1 - 1)

theorem width_exact {x fuel : Nat} (fits : x < 256^fuel) :
    x < 256^(widthAux fuel x) ∧ ∀ k, x < 256^k → widthAux fuel x ≤ k := by
  induction fuel generalizing x with
  | zero => exact ⟨fits,fun _ _ => Nat.zero_le _⟩
  | succ fuel ih =>
    rw [widthAux]
    split
    · next z => subst x; exact ⟨by decide,fun _ _ => Nat.zero_le _⟩
    · rw [Nat.pow_succ] at fits
      obtain ⟨size,minimal⟩ := ih (x := x/256) (by omega)
      constructor
      · rw [Nat.pow_succ]; omega
      · intro k ok
        cases k with
        | zero => simp at ok; omega
        | succ k =>
          rw [Nat.pow_succ] at ok
          exact Nat.succ_le_succ (minimal k (by omega))

theorem prefix_fits : 55^19 < 256^16 := by decide

def packed (heads : List Nat) : Nat :=
  47 * heads.length + total (fun i => width ((heads.drop (19*i)).take 19))
    (List.range ((heads.length+18)/19))

def single (tops : List Nat) := selector ++ fields tops 1
def converted (tops rem : List Nat) := g1 2 ++ fields rem 1 ++ single tops

set_option maxRecDepth 8192 in
theorem field_cost :
    packed (single pattern) = 8728 ∧
    packed (selector ++ fields pattern 2) = 13114 ∧
    packed (converted pattern pattern) = 13689 ∧
    packed (converted pattern (List.replicate 14 5 ++ [4])) = 13689 := by decide

theorem uniform_bytes {n : Nat} (lo : 73 ≤ n) (hi : n ≤ capacity) :
    packed (single ((placesFor n).map Place.top)) = 8728 ∧
    packed (converted ((placesFor n).map Place.top) pattern) = 13689 := by
  rw [(layout lo hi).2]
  exact ⟨field_cost.1,field_cost.2.2.1⟩

end Renewal.Packing
