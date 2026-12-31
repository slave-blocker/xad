import Availability.Information

/-! A public mark records the first reference to a prior slot by a
renewal ring. A reference does not imply a spend. Count the possible
excess or deficit of each issued record once, including duplicate slot
keys with their full multiplicity. -/
namespace Renewal.Exposure
open Xad

abbrev Flags := Nat → Bool
def blank : Flags := fun _ => false
def unite (a b : Flags) : Flags := fun i => a i || b i
def fresh (a b : Flags) : Flags := fun i => !a i && b i

def held (price : Nat → Nat) (a : Flags) (c : Coin) :=
  if a c.slot then price c.atoms else 0
def posted (cost : Range → Nat) (a : Flags) (r : Record) :=
  if a r.slot then cost r.span else 0

def Covers (price : Nat → Nat) (cost : Range → Nat) :=
  ∀ r x, Range.Has r x → price x ≤ cost r

theorem blank_value (price : Nat → Nat) (cs : List Coin) : total (held price blank) cs = 0 := by
  induction cs <;> simp_all [held,blank]

theorem turnover (price : Nat → Nat) (a b : Flags) (cs : List Coin) :
    total (held price (unite a b)) cs =
      total (held price a) cs + total (held price (fresh a b)) cs := by
  induction cs with
  | nil => rfl
  | cons c cs ih =>
    rw [total_cons,total_cons,total_cons,ih]
    simp only [held,unite,fresh]
    by_cases ha : a c.slot = true <;> simp [ha,Nat.add_assoc,Nat.add_left_comm,Nat.add_comm]

/-- Every live coin is an occurrence in the prior table, so counting
the full posted quantity over newly referenced records is conservative. -/
theorem holdings {price cost} {cs live : List Coin} {t : Table}
    (cap : Covers price cost) (a : Flags) (aligned : Aligned t cs) (sub : live.Sublist cs) :
    total (held price a) live ≤ total (posted cost a) t := by
  induction sub generalizing t with
  | slnil => exact Nat.zero_le _
  | cons _ _ ih =>
    cases aligned with
    | cons _ _ tail => exact Nat.le_trans (ih tail) (Nat.le_add_left _ _)
  | cons₂ _ _ ih =>
    cases aligned with
    | cons same inside tail =>
      apply Nat.add_le_add _ (ih tail)
      simp only [held,posted,same]
      split
      · exact cap _ _ inside
      · exact Nat.le_refl _

theorem erase_total {c : Coin} {xs : List Coin} (f : Coin → Nat) (mem : c ∈ xs) :
    total f (xs.erase c) + f c = total f xs := by
  induction xs with
  | nil => simp at mem
  | cons a xs ih =>
    by_cases ha : a = c
    · subst a
      rw [List.erase_cons_head,total_cons,Nat.add_comm]
    · have ht := (List.mem_cons.mp mem).resolve_left (Ne.symm ha)
      rw [List.erase_cons_tail (by simpa using ha),total_cons,total_cons,Nat.add_assoc,ih ht]

theorem debit_total {stock xs : List Coin} (f : Coin → Nat)
    (sub : xs ⊆ stock) (distinct : xs.Nodup) :
    total f (debit stock xs) + total f xs = total f stock := by
  induction xs generalizing stock with
  | nil => simp [debit]
  | cons c xs ih =>
    obtain ⟨fresh,nd⟩ := List.nodup_cons.mp distinct
    have once := erase_total f (sub (List.mem_cons.mpr (.inl rfl)))
    have more := ih (rest_available sub fresh) nd
    rw [debit,total_cons]
    omega

/-- This is the step that allows a marked decoy to become the real
source later. Its reserve stays in the ghost inventory until debit. -/
theorem release {price cost} {catalog : Catalog} {inventory : Inventory} {xs : List Coin}
    (cap : Covers price cost) (a b : Flags) (idx : Indexed catalog inventory)
    (sub : xs ⊆ inventory.left) (distinct : xs.Nodup) :
    total (held price (unite a b)) (debit inventory.left xs) +
      total (held price (unite a b)) xs ≤
    total (held price a) inventory.left + total (posted cost (fresh a b)) catalog.table := by
  rw [debit_total _ sub distinct,turnover]
  exact Nat.add_le_add_left (holdings cap _ idx.align idx.sub) _

def credit (p x : Nat) := x-p
def deficit (p x : Nat) := p-x
def high (p : Nat) (r : Range) := r.hi-p
def low (p : Nat) (r : Range) := p-r.lo

theorem credits (p : Nat) : Covers (credit p) (high p) :=
  fun _ _ h => Nat.sub_le_sub_right h.2 _
theorem deficits (p : Nat) : Covers (deficit p) (low p) :=
  fun _ _ h => Nat.sub_le_sub_left h.1 _

end Renewal.Exposure
