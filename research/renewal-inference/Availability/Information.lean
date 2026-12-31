import Availability.Room

/-! How much information must be made public for this example? The
individual after-cut receipt price and the aggregate reduction have
different disclosure costs. -/
namespace Renewal.Availability
open Xad Families

def grossFor (x : Nat) := retainedLimit - 3637 + x
def kept (x : Nat) := if x ≤ 3637 then 16498 else 16497
def prefixAtCut := past 326

theorem two_prices {x : Nat} (hi : x ≤ 16498) :
    cutAmount (grossFor x) 16498 = kept x := by
  have above : 3637 ≤ retainedLimit := by decide
  unfold kept grossFor
  split
  · rw [cutAmount,if_pos (by omega)]
  · exact one_lost (by omega) (Nat.le_refl _) (by rw [show retainedLimit = 182374487137 by decide]; omega)

theorem loss_for (x : Nat) : grossFor x - retainedLimit = x - 3637 := by
  have above : 3637 ≤ retainedLimit := by decide
  unfold grossFor
  omega

variable {q x : Nat} {s : State} {v : Tape}

/-- A funded, identical proposal in each realization. The reference
ledger determines the reduction and the after-cut price, whether or
not the restricted observer can authorize that proposal. -/
structure Outcome (q x : Nat) (v : Tape) (s : State) : Prop where
  earlier : Stage q x (period-1) count prefixAtCut v s
  target : Funded q (period-1) prefixAtCut v s
  gross : (proposal s (period-1)).master.created = grossFor x
  charge : reduction (proposal s (period-1)).master = x-3637
  price : cutAmount (proposal s (period-1)).master.created 16498 = kept x

theorem outcomes (hq : 2^254 ≤ q) :
    ∃ v, replay .strict start prefixAtCut = some v ∧
      ∀ x, 3 ≤ x → x ≤ 16498 → ∃ s, Outcome q x v s := by
  obtain ⟨v,_,_,pair,_,_⟩ := cutoff hq
  obtain ⟨_,pre⟩ := pair.low.valid
  have parsed := (checked hq pre).2.2.1
  refine ⟨v,parsed,?_⟩
  intro x lo hi
  obtain ⟨w,s,stage⟩ := prefix_exists (delay := 326) hq lo hi (by decide)
  obtain ⟨_,pastProof⟩ := stage.valid
  have eq := Option.some.inj (parsed.symm.trans (checked hq pastProof).2.2.1)
  subst w
  rw [show completed+326 = period-1 by decide] at stage
  have last : period-1 < period := by decide
  have gross := value_due stage last
  rw [show OrdinalSerial.due (period+(period-1+1)) = 0 by decide,Nat.add_zero] at gross
  have amount : (proposal s (period-1)).master.created = grossFor x := by
    rw [gross,paid,if_neg (by decide : count ≠ 0)]
    unfold grossFor retainedLimit reserve maxProver capacity period count
    omega
  have closing : (proposal s (period-1)).master.seal := by
    change (period+(period-1+1))%period = 0
    decide
  exact ⟨s,stage,funded hq stage last,amount,by rw [reduction,if_pos closing,amount,loss_for],
    by rw [amount,two_prices hi]⟩

/-- Even a different public computation with all earlier numerical
notices, the proposed notice and the original receipt amount as inputs
cannot compute the correct target price for every realization. -/
theorem no_price (hq : 2^254 ≤ q)
    (price : Families.Log → Notice → Nat → Nat) :
    ¬ ∀ x v s, Outcome q x v s → price prefixAtCut (publicView (period-1)) 16498 =
      cutAmount (proposal s (period-1)).master.created 16498 := by
  obtain ⟨_,_,all⟩ := outcomes hq
  obtain ⟨s,low⟩ := all 3637 (by decide) (by decide)
  obtain ⟨t,high⟩ := all 3638 (by decide) (by decide)
  intro exact
  have equal := ((exact _ _ s low).trans low.price).symm.trans ((exact _ _ t high).trans high.price)
  exact (by decide : kept 3637 ≠ kept 3638) equal

/-- A signal must distinguish the two classes if it determines the
target's price. Distinguishing the two classes also suffices for that
one price. This does not claim that a truthful signal is available. -/
theorem price_classes {A : Type} (signal : Nat → A) :
    (∃ get : A → Nat, ∀ x, 3 ≤ x → x ≤ 16498 → get (signal x) = cutAmount (grossFor x) 16498) ↔
    (∀ x y, 3 ≤ x → x ≤ 3637 → 3637 < y → y ≤ 16498 → signal x ≠ signal y) := by
  constructor
  · rintro ⟨get,ok⟩ x y lo hi more cap eq
    have low := ok x lo (by omega)
    have high := ok y (by omega) cap
    rw [two_prices (by omega),kept,if_pos hi,eq] at low
    rw [two_prices cap,kept,if_neg (by omega)] at high
    omega
  · intro sep

    refine ⟨fun a => @ite Nat (∃ y, 3 ≤ y ∧ y ≤ 3637 ∧ signal y = a) (Classical.propDecidable _) 16498 16497,?_⟩
    intro x lo hi
    rw [two_prices hi,kept]
    dsimp only
    by_cases small : x ≤ 3637
    · rw [if_pos small,if_pos (show ∃ y, 3 ≤ y ∧ y ≤ 3637 ∧ signal y = signal x from ⟨x,lo,small,rfl⟩)]
    · rw [if_neg small,if_neg]
      rintro ⟨y,low,high,equal⟩
      exact sep y x low high (by omega) hi equal

/-- Public exact aggregate reduction determines every earlier amount
above the boundary in this family, even though its payment was unquoted. -/
theorem recover (h : Outcome q x v s) (high : 3637 < x) :
    reduction (proposal s (period-1)).master + 3637 = x := by
  rw [h.charge,Nat.sub_add_cancel (Nat.le_of_lt high)]

theorem reduction_classes {A : Type} (signal : Nat → A) (decode : A → Nat)
    (ok : ∀ x, 3 ≤ x → x ≤ 16498 → decode (signal x) = grossFor x - retainedLimit)
    {x y : Nat} (lo : 3637 ≤ x) (hi : x ≤ 16498)
    (lo' : 3637 ≤ y) (hi' : y ≤ 16498) (same : signal x = signal y) : x = y := by
  have a := ok x (by omega) hi
  have b := ok y (by omega) hi'
  rw [same,loss_for] at a
  rw [loss_for] at b
  omega

theorem classes :
    16498 - 3 + 1 = 16496 ∧ 3637 - 3 + 1 = 3635 ∧
    16498 - 3637 = 12861 ∧ 16498 - 3637 + 1 = 12862 := by decide

end Renewal.Availability
