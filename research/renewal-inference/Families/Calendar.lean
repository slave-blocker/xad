import Families.Path

/-! A logical period number is distinct from a wrapped protocol height.
Reward positions use the logical number in their serial namespaces. -/
namespace Renewal.Families
open Xad

def reset (h : Nat) := if h = 7*period then 3*period else h
def opening : Nat → Nat
  | 0 => 0
  | k+1 => reset (opening k) + period

def baseHeight (k : Nat) := reset (opening k)
def atStep (k i : Nat) := if i = 0 then opening k else baseHeight k + i
def rate (k : Nat) := subsidy (opening (k+1))

theorem open_bounds (k) : opening k ≤ 7*period ∧ opening k % period = 0 := by
  induction k with
  | zero => exact ⟨by decide,rfl⟩
  | succ k ih =>
    rw [opening,reset]
    split
    · decide
    · unfold period at *; omega

theorem base_bounds (k) : baseHeight k ≤ 6*period ∧ baseHeight k % period = 0 := by
  have := open_bounds k
  unfold baseHeight reset
  split
  · decide
  · unfold period at *; omega

theorem next_step {i : Nat} (k) (inside : i < period) :
    nextHeight (atStep k i) = baseHeight k + (i+1) := by
  have range := base_bounds k
  cases i with
  | zero =>
    simp only [atStep,if_true,nextHeight,baseHeight,reset]
    split <;> rfl
  | succ i =>
    have ne : baseHeight k + (i+1) ≠ 7*period := by omega
    simp only [atStep,Nat.succ_ne_zero,if_false,nextHeight,if_neg ne,Nat.add_assoc]

theorem unsealed {i : Nat} (k) (pos : 0 < i) (inside : i < period) :
    (baseHeight k + i) % period ≠ 0 := by
  have := (base_bounds k).2
  unfold period at *
  omega

theorem constant_rate {i : Nat} (k) (pos : 0 < i) (le : i ≤ period) :
    subsidy (baseHeight k + i) = rate k := by
  have := base_bounds k
  change _ = subsidy (baseHeight k + period)
  unfold subsidy period at *
  repeat' first | omega | split

def share (k : Nat) := rate k / 16

theorem rates (k) :
    rate k = 16 * share k ∧ share k ≤ 16500 ∧ rate k ≤ 264000 ∧ 0 < share k := by
  dsimp only [share,rate,subsidy]
  have pos : opening (k+1) ≠ 0 := by rw [opening]; unfold period; omega
  rw [if_neg pos]; split <;> decide

def coin (k slot amount : Nat) : Coin := ⟨slot,.serial (k*10000000+slot),amount⟩
def miner (k i j : Nat) := coin k (16*i+j) (share k)
def extras (k i : Nat) := (List.range' 1 15).map (miner k i)
def minted (k i fee : Nat) :=
  coin k (16*i) (share k + fee) :: extras k i

theorem earned (k i fee : Nat) : value (minted k i fee) = rate k + fee := by
  have rem : value (extras k i) = 15 * share k := by
    unfold extras
    generalize h : List.range' 1 15 = l
    have length : l.length = 15 := by rw [← h,List.length_range']
    rw [← length]
    clear h length
    induction l with
    | nil => simp [value]
    | cons j l ih =>
      change share k + value (l.map (miner k i)) = _
      rw [ih,List.length_cons,Nat.succ_mul,Nat.add_comm]
  change share k + fee + value (extras k i) = _
  rw [rem,(rates k).1]
  omega

theorem small_rewards {k i fee n} (bound : share k + fee ≤ n) :
    Small n ((minted k i fee).map reward) := by
  intro r hr
  obtain ⟨c,hc,rfl⟩ := List.mem_map.mp hr
  change c.atoms ≤ n
  rcases List.mem_cons.mp hc with rfl | rest
  · exact bound
  · obtain ⟨j,_,rfl⟩ := List.mem_map.mp rest
    change share k ≤ n
    omega

def monthDay (j : Nat) := j*21600 + 1
def monthly (k j : Nat) := miner k (monthDay j) 0
def sourceRow (k : Nat) := (List.range 16).map (monthly k)
def others (k : Nat) := (List.range 15).map (monthly k)

theorem member_month {j : Nat} (h : j < 16) :
    0 < monthDay j ∧ monthDay j ≤ period - 1 := by unfold monthDay period; omega

theorem months (j : Nat) : (monthDay j - 1)/21600 = j := by rw [monthDay,Nat.add_sub_cancel,Nat.mul_div_cancel _ (by decide : 0 < 21600)]

theorem first_issued (k i : Nat) : miner k i 0 ∈ minted k i 0 :=
  by rw [minted, Nat.add_zero, miner, Nat.add_zero]; exact List.mem_cons_self _ _

theorem source_length (k) : (sourceRow k).length = 16 ∧ (others k).length = 15 := by
  simp [sourceRow,others]

end Renewal.Families
