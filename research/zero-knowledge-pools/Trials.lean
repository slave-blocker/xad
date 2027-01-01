import Boundary

namespace ZeroPools.Trials
open Xad

/-! A correlated prefix followed by an exact close. Each individual gross
is hidden in this projection even though their sum becomes public. -/
def before : Frontier Nat := [(⟨4*period-2,374,2*period*6000-374-12000⟩,0)]
def first : Notice := ⟨4*period-1,2,6002,0,0⟩
def last : Notice := ⟨4*period,2,6002,0,0⟩
def choose : Expand Nat := fun _ => [(100,274),(274,100)]
def complete : Expand Nat := fun p => [(p.2,0)]
def independent : Expand Nat := fun _ => [(100,0),(274,0)]
def pending : Frontier Nat :=
  [(⟨4*period-1,274,2*period*6000-274-6000⟩,274),
   (⟨4*period-1,100,2*period*6000-100-6000⟩,100)]
def closed : Frontier Nat := List.replicate 2 (⟨4*period,2*period*6000,0⟩,0)

theorem correlated :
    audit before first 0 choose = some pending ∧
    audit pending last 0 complete = some closed ∧
    audit pending last 0 independent = none ∧
    audit pending {last with miner := 6003} 0 complete = none ∧
    audit pending {last with loss := 1} 0 complete = none ∧
    audit pending last 20 complete = none ∧
    audit pending last 0 (fun _ => []) = none := by decide

/-- Two possible import totals give the same closing stock. Only one
can retain the indicated scale. -/
def crowded : Frontier Nat := [(⟨7*period-1,1000,retainedLimit-6100⟩,0)]
def priced : Notice := ⟨7*period,2,6002,0,1⟩
def moved (d : Nat) : Expand Nat := fun _ => [(d,0)]
def full : Frontier Nat := [(⟨7*period,retainedLimit,0⟩,0)]

theorem conflict :
    audit crowded priced 0 (moved 101) = some full ∧
    audit crowded priced 0 (moved 100) = none ∧
    audit crowded priced 0 (fun _ => [(100,0),(101,0)]) = none ∧
    audit crowded {priced with loss := 0} 0 (moved 100) = some full ∧
    cutAmount (retainedLimit+1) 16498 = 16497 := by decide

def next : Notice := ⟨3*period+1,0,6000,maxProver,0⟩

theorem rollover :
    audit full next maxProver (moved 0) =
      some [(⟨3*period+1,retainedLimit,6000+maxProver⟩,0)] ∧
    audit full {next with height := 7*period+1} maxProver (moved 0) = none ∧
    audit full {next with prover := maxProver+1} (maxProver+1) (moved 0) = none ∧
    audit full {next with fees := 1, miner := 6001} maxProver (moved 0) = none := by decide

end ZeroPools.Trials
