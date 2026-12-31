import Xad.Verification

/-! No public balances, master credits, debit totals, reserve checks or
global supply bounds in the transition. The two 'left' lists and actual
selections are mathematical witnesses, unavailable to the validator. -/
namespace Independent
open Xad

structure Book where
  tip : Nat
  prior : Inventory
  current : Inventory
  older : List Tag
  recent : List Tag

def start : Book := ⟨0, emptyStock, emptyStock, [], []⟩
def Book.marks (s : Book) := s.older ++ s.recent
def Book.live (s : Book) := value s.prior.left + value s.current.left

structure CoveredBook (s : Book) : Prop where
  old : Covered s.prior.issued s.prior.left s.marks
  now : Covered s.current.issued s.current.left s.recent

theorem start_covered : CoveredBook start := by
  constructor <;> simp [start, emptyStock, Covered]

structure Body where
  height : Nat
  prover : Nat
  payments : List Payment
  rewards : List Coin

def Body.batch (b : Body) := collect b.payments
def Body.tags (b : Body) := stamps (b.batch.old ++ b.batch.current)
def Body.issue (b : Body) := subsidy b.height + b.prover
def Body.seal (b : Body) := b.height % period = 0
instance (b : Body) : Decidable b.seal := inferInstanceAs (Decidable (b.height % period = 0))

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable {q : Nat} {m : Encoding F q}

/-- Entitlement is determined independently by consensus. The reward
equation checks the actual outputs, with fees counted exactly once. -/
structure Admit (m : Encoding F q) (s : Book) (b : Body) (earned : Nat) : Prop where
  height : b.height = nextHeight s.tip
  authorized : b.prover = earned
  size : b.prover = 0 ∨ 20 ≤ b.prover ∧ b.prover ≤ maxProver
  checks : ∀ p ∈ b.payments, Evidence m s.prior.issued s.current.issued p
  distinct : b.tags.Nodup
  fresh : ∀ t ∈ b.tags, t ∉ s.marks
  payout : value b.rewards + b.batch.burn = b.issue + b.batch.fee

def oldRest (s : Book) (b : Body) : Inventory :=
  ⟨s.prior.issued, debit s.prior.left (selected b.batch.old)⟩

def newRest (s : Book) (b : Body) : Inventory :=
  let credits := b.batch.outputs ++ b.rewards
  ⟨s.current.issued ++ credits, debit s.current.left (selected b.batch.current) ++ credits⟩

/-- Scale is arbitrary here. With gross ≤ retainedLimit the cut is
the identity. Correct selection of the v14 scale is proved separately. -/
def step (s : Book) (b : Body) (gross : Nat) : Book :=
  let tags := s.recent ++ b.tags
  if b.seal then
    ⟨b.height, roll (newRest s b) gross, emptyStock, tags, []⟩
  else
    ⟨b.height, oldRest s b, newRest s b, s.older, tags⟩

def expires (s : Book) (b : Body) :=
  if b.seal then value (oldRest s b).left else 0

def haircut (s : Book) (b : Body) (gross : Nat) :=
  let a := newRest s b
  if b.seal then value a.left - value (roll a gross).left else 0

theorem shrink (a : Inventory) (gross : Nat) :
    value (roll a gross).left ≤ value a.left := by
  simp only [value, roll, total_map, scaled]
  induction a.left with
  | nil => exact Nat.le_refl _
  | cons c cs ih =>
    apply Nat.add_le_add _ ih
    unfold cutAmount
    split
    · exact Nat.le_refl _
    · next large =>
      have pos : 0 < gross := by omega
      apply Nat.le_of_mul_le_mul_left _ pos
      rw [Nat.mul_comm gross, Nat.mul_comm gross]
      exact Nat.le_trans (Nat.div_mul_le_self _ _)
        (Nat.mul_le_mul_left c.atoms (Nat.le_of_not_le large))

variable [Scalar.Laws F] {s : Book} {b : Body} {e : Nat}

/-- A fresh, bound selection can only debit an unconsumed occurrence. -/
theorem charges (hq : 2^254 ≤ q) (hs : CoveredBook s) (h : Admit m s b e) :
    value (oldRest s b).left + b.batch.moved = value s.prior.left ∧
    value (newRest s b).left + b.batch.burn =
      value s.current.left + b.batch.moved + b.issue ∧
    b.batch.inNow ≤ value s.current.left ∧
    b.batch.fee ≤ value s.current.left + b.batch.moved := by
  have bal : Balanced s.prior.issued s.current.issued b.batch :=
    block_balance hq (fun p hp => evidence_local hq (h.checks p hp))
  have tags : b.tags = stamps b.batch.old ++ stamps b.batch.current := List.map_append _ _ _
  have nd := h.distinct
  have fresh := h.fresh
  rw [tags, List.Nodup, List.pairwise_append] at nd
  rw [tags] at fresh
  have old := debit_exact
    (redeemable hs.old (List.Subset.refl _) bal.linksOld bal.lookupOld
      (fun t ht => fresh t (List.mem_append.mpr (.inl ht))))
    (no_double_debit bal.linksOld nd.1)
  have recent : s.recent ⊆ s.marks := fun _ ht => List.mem_append.mpr (.inr ht)
  have now := debit_exact
    (redeemable hs.now recent bal.linksNow bal.lookupNow
      (fun t ht => fresh t (List.mem_append.mpr (.inr ht))))
    (no_double_debit bal.linksNow nd.2.1)
  have moved := bal.migration
  have paid := bal.payment
  have reward := h.payout
  simp only [oldRest, newRest, Payment.inOld, Payment.inNow, Payment.credit,
    value, total_append] at old now moved paid reward ⊢
  omega

theorem step_covered (hq : 2^254 ≤ q) (hs : CoveredBook s) (h : Admit m s b e)
    (gross : Nat) : CoveredBook (step s b gross) := by
  have bal : Balanced s.prior.issued s.current.issued b.batch :=
    block_balance hq (fun p hp => evidence_local hq (h.checks p hp))
  have tags : b.tags = stamps b.batch.old ++ stamps b.batch.current := List.map_append _ _ _
  have now : Covered (newRest s b).issued (newRest s b).left (s.recent ++ b.tags) := by
    apply issued_covered
    apply debit_covered hs.now bal.linksNow
    · exact fun _ ht => List.mem_append.mpr (.inl ht)
    · intro t ht
      simp only [tags, List.mem_append]
      exact .inr (.inr ht)
  unfold step
  split
  · refine ⟨?_, by simp [emptyStock, Covered]⟩
    simpa only [Book.marks, List.append_nil, roll] using scale_covered now gross
  · refine ⟨?_, now⟩
    apply debit_covered hs.old bal.linksOld
    · intro t ht
      simp only [Book.marks, ← List.append_assoc]
      exact List.mem_append.mpr (.inl ht)
    · intro t ht
      simp only [Book.marks, tags, List.mem_append]
      exact .inr (.inr (.inl ht))

theorem exact_step (hq : 2^254 ≤ q) (hs : CoveredBook s) (h : Admit m s b e)
    (gross : Nat) :
    s.live + b.issue = (step s b gross).live + b.batch.burn +
      expires s b + haircut s b gross := by
  obtain ⟨old, now, _⟩ := charges hq hs h
  have smaller := shrink (newRest s b) gross
  have zero : value emptyStock.left = 0 := rfl
  unfold Book.live step expires haircut
  split <;> simp only <;> omega

/-- The trace labels record the external entitlement and scale used.
Neither cumulative issuance nor losses are inputs to admission. -/
structure Entry where
  body : Body
  earned : Nat
  gross : Nat

def Entry.issued (x : Entry) := subsidy x.body.height + x.earned
def Entry.lost (s : Book) (x : Entry) :=
  x.body.batch.burn + expires s x.body + haircut s x.body x.gross

inductive Path (m : Encoding F q) (base : Book) : List Entry → Book → Nat → Prop
  | nil : Path m base [] base 0
  | snoc {xs s losses x} : Path m base xs s losses → Admit m s x.body x.earned →
      Path m base (xs ++ [x]) (step s x.body x.gross) (losses + x.lost s)

theorem conservation (hq : 2^254 ≤ q) {base xs losses}
    (hb : CoveredBook base) (run : Path m base xs s losses) :
    CoveredBook s ∧ base.live + total Entry.issued xs = s.live + losses := by
  induction run with
  | nil => exact ⟨hb, rfl⟩
  | @snoc xs t losses x _ h ih =>
    have eq := exact_step hq ih.1 h x.gross
    have issued : x.issued = x.body.issue := by
      rw [Entry.issued, Body.issue, h.authorized]
    refine ⟨step_covered hq ih.1 h _, ?_⟩
    rw [total_append, total_cons, total_nil, issued, Entry.lost]
    omega

theorem from_genesis (hq : 2^254 ≤ q) {xs losses} (run : Path m start xs s losses) :
    total Entry.issued xs = s.live + losses := by
  simpa only [show start.live = 0 from rfl, Nat.zero_add] using
    (conservation hq start_covered run).2

end Independent
