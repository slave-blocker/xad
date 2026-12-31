import Xad.Ledger

/-! Limits of the public evidence when a premise is dropped.
These are countermodels to weakened specifications, not signed XAD blocks.
For the arithmetic examples 1 XAD = 10,000 atoms. -/
namespace Xad.Examples

def boot (i : Nat) : Coin := ⟨i, .serial i, 16500⟩
def ring := (List.range 16).map boot
def rows (n : Nat) := List.replicate n ring
def pick (i : Nat) : Pick := ⟨ring, boot (i % 16), .serial i⟩
def picks (n : Nat) := (List.range n).map pick

theorem same_rows (n : Nat) : (picks n).map Pick.row = rows n := by
  simp [picks, pick, Function.comp_def, List.map_const', rows]

theorem fresh_labels (n : Nat) : (stamps (picks n)).Nodup := by
  simp only [stamps, picks, List.map_map, List.Nodup, List.pairwise_map, Function.comp_def, pick]
  exact List.Pairwise.imp (fun ne eq => ne (Tag.serial.inj eq)) (List.nodup_range n)

theorem full_overlap : Feasible (rows 16) := by
  rw [← same_rows]
  apply matching_follows _ (fresh_labels 16)
  intro p hp
  obtain ⟨i, hi, rfl⟩ := List.mem_map.mp hp
  have lt := List.mem_range.mp hi
  simp only [pick, Nat.mod_eq_of_lt lt]
  exact ⟨List.mem_map.mpr ⟨i, hi, rfl⟩, rfl⟩

theorem repeated_selection :
    (∀ p ∈ picks 17, p.source ∈ p.row) ∧
    (pick 16).source = (pick 0).source ∧ (pick 16).stamp ≠ (pick 0).stamp := by
  refine ⟨?_, rfl, by decide⟩
  intro p hp
  obtain ⟨i, _, rfl⟩ := List.mem_map.mp hp
  exact List.mem_map.mpr ⟨i % 16, List.mem_range.mpr (Nat.mod_lt _ (by decide)), rfl⟩

theorem seventeenth_impossible : ¬ Feasible (rows 17) := by
  intro matching
  have limit := hall_bound (pool := ring) matching (by
    intro row hr
    have eq := (List.mem_replicate.mp hr).2
    exact eq ▸ List.Subset.refl _)
  simp [rows, ring] at limit

/-- 17 labels can be distinct without having 17 different funding sources.
Height 62 has two mature sets, but this family names only the first one. -/
def before62 : Pools := ⟨61, 0, 61 * 264000⟩
def proposal62 : Master := ⟨62, 61 * 264000, 0, 17, 0, 0, 62 * 264000⟩

theorem independent_rejection :
    Monetary before62 proposal62 0 ∧ (stamps (picks 17)).Nodup ∧
    ¬ Feasible (rows 17) ∧ ¬ Bound (picks 17) := by
  refine ⟨by decide, fresh_labels 17, seventeenth_impossible, ?_⟩
  intro h
  apply seventeenth_impossible
  rw [← same_rows]
  exact matching_follows h (fresh_labels 17)

/-- A split in a group of sixteen payments, each paying one atom. The other
fifteen all credit exactly 16,499 atoms in total per payment. -/
structure Split where
  left : Nat
  right : Nat
  deriving DecidableEq, Repr

def Split.balanced (w : Split) : Prop := w.left + w.right + 1 = 16500
def Split.positive (w : Split) : Prop := 0 < w.left ∧ 0 < w.right ∧
  w.left ≤ capacity ∧ w.right ≤ capacity

def before61 : Pools := ⟨60, 0, 60 * 264000⟩
def proposal61 : Master := ⟨61, 60 * 264000, 0, 16, 0, 0, 61 * 264000⟩
def leftOK : Split := ⟨8250,8249⟩
def rightOK : Split := ⟨8249,8250⟩
def extra : Split := ⟨8250,8250⟩

/-- Same public funding facts, including serials. Confidential proof
bytes are deliberately not observations of this public projection. -/
structure Projection where
  parent : Pools
  master : Master
  candidates : List (List Coin)
  tags : List Tag
  fees : List Nat
  outputCounts : List Nat
  deriving DecidableEq

def child (j amount : Nat) : Coin := ⟨1000 + j, .serial (1000 + j), amount⟩

def splitPayment (i : Nat) (w : Split) : Payment :=
  ⟨[], [pick i], [child (2 * i) w.left, child (2 * i + 1) w.right], 0, 1, 0⟩

def paymentsFor (w : Split) :=
  splitPayment 0 w :: (List.range 15).map (fun i => splitPayment (i + 1) leftOK)

def blockFor (w : Split) : Block :=
  ⟨proposal61, paymentsFor w, (List.range 16).map (fun i =>
    (⟨2000 + i, .serial (2000 + i), 16501⟩ : Coin))⟩

def observe (b : Block) : Projection :=
  ⟨before61, b.master, b.picks.map Pick.row, b.tags,
   b.payments.map Payment.fee, b.payments.map (fun p => p.outputs.length)⟩

def publicView (w : Split) := observe (blockFor w)

theorem identical_projection (a b : Split) : publicView a = publicView b := by rfl

theorem observed_rows (w : Split) :
    (publicView w).candidates = rows 16 ∧ (publicView w).tags = stamps (picks 16) ∧
    (publicView w).fees = List.replicate 16 1 ∧
    (publicView w).outputCounts = List.replicate 16 2 := by
  exact ⟨rfl, rfl, rfl, rfl⟩

def resources (w : Split) : Nat :=
  (before61.stock - (blockFor w).batch.inNow) + value (blockFor w).minted

theorem one_atom :
    Monetary before61 proposal61 0 ∧ Feasible (rows 16) ∧
    (stamps (picks 16)).Nodup ∧
    resources leftOK = (finish before61 proposal61).stock ∧
    resources rightOK = (finish before61 proposal61).stock ∧
    resources extra = (finish before61 proposal61).stock + 1 := by
  exact ⟨by decide, full_overlap, fresh_labels 16, by decide, by decide, by decide⟩

theorem both_possible :
    leftOK.balanced ∧ rightOK.balanced ∧ ¬extra.balanced ∧
    leftOK.positive ∧ rightOK.positive ∧ extra.positive := by
  unfold Split.balanced Split.positive
  decide

/-- Every public decision that accepts the legal split also accepts the
inflated one if it sees only the public funding projection. -/
theorem public_limit (accept : Projection → Prop)
    (live : ∀ w : Split, w.positive → w.balanced → accept (publicView w)) :
    accept (publicView extra) :=
  live leftOK both_possible.2.2.2.1 both_possible.1

/-- Even together, three independent accept/reject decisions cannot
guarantee an alarm without a false alarm on a balanced split. The wallets
do not exchange their openings. -/
theorem no_independent_alarm (accept : Projection → Prop)
    (first second : Projection → Nat → Prop)
    (live : ∀ w : Split, w.positive → w.balanced →
      accept (publicView w) ∧ first (publicView w) w.left ∧ second (publicView w) w.right) :
    accept (publicView extra) ∧ first (publicView extra) extra.left ∧
      second (publicView extra) extra.right := by
  obtain ⟨a, b, _, pa, pb, _⟩ := both_possible
  have goodL := live leftOK pa a
  have goodR := live rightOK pb b
  exact ⟨goodL.1, goodL.2.1, goodR.2.2⟩

theorem instant_detection_impossible (accept : Projection → Prop)
    (first second : Projection → Nat → Prop)
    (live : ∀ w : Split, w.positive → w.balanced →
      accept (publicView w) ∧ first (publicView w) w.left ∧ second (publicView w) w.right)
    (sound : ∀ w : Split, w.positive → accept (publicView w) →
      first (publicView w) w.left → second (publicView w) w.right →
      resources w ≤ (finish before61 proposal61).stock) : False := by
  obtain ⟨pub, a, b⟩ := no_independent_alarm accept first second live
  have le := sound extra both_possible.2.2.2.2.2 pub a b
  have eq := one_atom.2.2.2.2.2
  omega

/-- A correct projected amount check rules the excess out immediately. -/
theorem exact_amount_rejects_extra {q : Nat} (hq : 2^254 ≤ q) :
    16500 % q ≠ (extra.left + extra.right + 1) % q := by
  intro equal
  exact both_possible.2.2.1 (lift_transfer hq (by decide) (by decide) equal).symm

/-- Correct and incorrect one-atom public proposals use the same parent. -/
theorem atomic_example :
    propose before61 { proposal61 with created := proposal61.created + 1 } 0 = none ∧
    propose before61 { proposal61 with
      carry := proposal61.carry + 1
      created := proposal61.created + 1 } 0 = none ∧
    propose before61 proposal61 0 = some (finish before61 proposal61) := by decide

end Xad.Examples
