import Xad.Payments
import Xad.Public

/-! A refinement relation for the public and confidential ledgers.
Only the issued records, pools and spent tags are observable. The left
lists and the payment selections are ghost state for this proof. -/
namespace Xad

structure Inventory where
  issued : List Coin
  left : List Coin
  deriving DecidableEq, Repr

def emptyStock : Inventory := ⟨[], []⟩

structure State where
  pools : Pools
  prior : Inventory
  current : Inventory
  olderMarks : List Tag
  recentMarks : List Tag
  deriving DecidableEq, Repr

def State.marks (s : State) := s.olderMarks ++ s.recentMarks

def State.outstanding (s : State) := value s.prior.left + value s.current.left

def initial : State := ⟨genesis, emptyStock, emptyStock, [], []⟩

/-- Keeping the current-period invariant with just recent tags is essential.
At the next cut the older index will be forgotten. -/
structure Sound (s : State) : Prop where
  valid : s.pools.valid
  priorCover : Covered s.prior.issued s.prior.left s.marks
  currentCover : Covered s.current.issued s.current.left s.recentMarks
  priorBound : value s.prior.left ≤ s.pools.prior
  currentBound : value s.current.left ≤ s.pools.current

theorem initial_sound : Sound initial :=
  ⟨genesis_valid, by simp [initial, Covered, emptyStock],
   by simp [initial, Covered, emptyStock], Nat.le_refl _, Nat.le_refl _⟩

structure Block where
  master : Master
  payments : List Payment
  rewards : List Coin
  deriving DecidableEq, Repr

def Block.batch (b : Block) := collect b.payments
def Block.picks (b : Block) := b.batch.old ++ b.batch.current
def Block.tags (b : Block) := stamps b.picks
def Block.minted (b : Block) := b.batch.outputs ++ b.rewards

/-- The eligibility function for prover rewards is external to this proof.
Fees include registration burns. All payments read the same parent. -/
structure Accepted (q : Nat) (s : State) (b : Block) (earned : Nat) : Prop where
  publicCheck : Monetary s.pools b.master earned
  localCheck : ∀ p ∈ b.payments, Local q s.prior.issued s.current.issued p
  distinct : b.tags.Nodup
  fresh : ∀ t ∈ b.tags, t ∉ s.marks
  moved : b.master.moved = b.batch.moved
  fees : b.master.fees = b.batch.fee
  burn : b.master.burn = b.batch.burn
  payout : value b.rewards + b.master.burn = b.master.issue + b.master.fees

theorem accepted_matching {q s b e} (hq : 2^254 ≤ q) (h : Accepted q s b e) :
    Feasible (b.picks.map Pick.row) := by
  have bal : Balanced s.prior.issued s.current.issued b.batch := block_balance hq h.localCheck
  exact matching_follows (bound_append bal.linksOld bal.linksNow) h.distinct

theorem redeemable {issued left seen spent ps}
    (covered : Covered issued left seen) (retained : seen ⊆ spent)
    (bound : Bound ps) (lookup : selected ps ⊆ issued)
    (fresh : ∀ t ∈ stamps ps, t ∉ spent) :
    selected ps ⊆ left := by
  intro c hc
  rcases covered c (lookup hc) with live | marked
  · exact live
  · have tagged : c.tag ∈ stamps ps := by
      rw [markers_agree bound]
      exact List.mem_map.mpr ⟨c, hc, rfl⟩
    exact False.elim (fresh c.tag tagged (retained marked))

def remainingOld (s : State) (b : Block) : Inventory :=
  ⟨s.prior.issued, debit s.prior.left (selected b.batch.old)⟩

def remainingNow (s : State) (b : Block) : Inventory :=
  ⟨s.current.issued ++ b.minted,
   debit s.current.left (selected b.batch.current) ++ b.minted⟩

def roll (a : Inventory) (gross : Nat) : Inventory :=
  ⟨a.issued.map (scaled gross), a.left.map (scaled gross)⟩

def advance (s : State) (b : Block) : State :=
  let pools := finish s.pools b.master
  let marks := s.recentMarks ++ b.tags
  if b.master.seal then
    ⟨pools, roll (remainingNow s b) b.master.created, emptyStock, marks, []⟩
  else
    ⟨pools, remainingOld s b, remainingNow s b, s.olderMarks, marks⟩

theorem split_tags (b : Block) :
    b.tags = stamps b.batch.old ++ stamps b.batch.current := by
  simp [Block.tags, Block.picks, stamps]

theorem fresh_parts {q s b e} (h : Accepted q s b e) :
    (∀ t ∈ stamps b.batch.old, t ∉ s.marks) ∧
    (∀ t ∈ stamps b.batch.current, t ∉ s.marks) := by
  have fresh := h.fresh
  rw [split_tags] at fresh
  exact ⟨fun t ht => fresh t (List.mem_append.mpr (.inl ht)),
         fun t ht => fresh t (List.mem_append.mpr (.inr ht))⟩

theorem no_duplicate_parts {q s b e} (h : Accepted q s b e) :
    (stamps b.batch.old).Nodup ∧ (stamps b.batch.current).Nodup := by
  have nd := h.distinct
  rw [split_tags, List.Nodup, List.pairwise_append] at nd
  exact ⟨nd.1, nd.2.1⟩

theorem exact_charges {q s b e} (hq : 2^254 ≤ q) (hs : Sound s) (h : Accepted q s b e) :
    value (remainingOld s b).left + b.master.moved = value s.prior.left ∧
    value (remainingNow s b).left + b.master.burn =
      value s.current.left + b.master.moved + b.master.issue := by
  have bal : Balanced s.prior.issued s.current.issued b.batch := block_balance hq h.localCheck
  obtain ⟨fp, fc⟩ := fresh_parts h
  obtain ⟨np, nc⟩ := no_duplicate_parts h
  have op := redeemable hs.priorCover (List.Subset.refl _) bal.linksOld bal.lookupOld fp
  have register : s.recentMarks ⊆ s.marks :=
    fun _ ht => List.mem_append.mpr (.inr ht)
  have oc := redeemable hs.currentCover register bal.linksNow bal.lookupNow fc
  have old := debit_exact op (no_double_debit bal.linksOld np)
  have cur := debit_exact oc (no_double_debit bal.linksNow nc)
  have migrated := bal.migration
  have equal := bal.payment
  have reward := h.payout
  have fees := h.fees
  have moved := h.moved
  simp only [remainingOld, remainingNow, Block.minted, Payment.inOld, Payment.inNow,
    Payment.credit, value, total_append] at old cur migrated equal reward ⊢
  omega

theorem still_covered {q s b e} (hq : 2^254 ≤ q) (hs : Sound s) (h : Accepted q s b e) :
    Covered (remainingOld s b).issued (remainingOld s b).left
      (s.olderMarks ++ (s.recentMarks ++ b.tags)) ∧
    Covered (remainingNow s b).issued (remainingNow s b).left (s.recentMarks ++ b.tags) := by
  have bal : Balanced s.prior.issued s.current.issued b.batch := block_balance hq h.localCheck
  constructor
  · apply debit_covered hs.priorCover bal.linksOld
    · intro t ht
      rw [← List.append_assoc]
      exact List.mem_append.mpr (.inl ht)
    · intro t ht
      simp only [split_tags, List.mem_append]
      exact .inr (.inr (.inl ht))
  · apply issued_covered
    apply debit_covered hs.currentCover bal.linksNow
    · exact fun _ ht => List.mem_append.mpr (.inl ht)
    · intro t ht
      simp only [split_tags, List.mem_append]
      exact .inr (.inr ht)

theorem pre_cut_bounds {q s b e} (hq : 2^254 ≤ q) (hs : Sound s) (h : Accepted q s b e) :
    value (remainingOld s b).left ≤ s.pools.prior - b.master.moved ∧
    value (remainingNow s b).left ≤ b.master.created := by
  obtain ⟨old, cur⟩ := exact_charges hq hs h
  obtain ⟨_, _, _, _, carry, _, _, _, _, credit, _⟩ := h.publicCheck
  have bo := hs.priorBound
  have bc := hs.currentBound
  omega

/-- One step, including the last renewal before expiry, preserves backing.
No predicate here inspects a funding graph or a private signing key. -/
theorem step_sound {q s b e} (hq : 2^254 ≤ q) (hs : Sound s) (h : Accepted q s b e) :
    Sound (advance s b) := by
  have valid := finish_valid hs.valid h.publicCheck
  obtain ⟨past, present⟩ := still_covered hq hs h
  obtain ⟨old, cur⟩ := pre_cut_bounds hq hs h
  by_cases cut : b.master.seal
  · have converted := cut_total Coin.atoms (remainingNow s b).left cur
    have cover := scale_covered present b.master.created
    simp only [advance, if_pos cut]
    refine ⟨valid, ?_, ?_, ?_, ?_⟩
    · simpa only [State.marks, List.append_nil, roll] using cover
    · simp [emptyStock, Covered]
    · simpa only [finish, if_pos cut, roll, value, total_map, scaled] using converted
    · simp [emptyStock, value]
  · simp only [advance, if_neg cut]
    refine ⟨valid, past, present, ?_, ?_⟩
    · simpa only [finish, if_neg cut] using old
    · simpa only [finish, if_neg cut] using cur

def Rule := State → Block → Prop
def unrestricted : Rule := fun _ _ => True

/-- Any finite path on a branch. A pruned starting state must itself be
sound. A reorganization uses a different path from a common sound prefix. -/
inductive Run (q : Nat) (extra : Rule) : State → List (Block × Nat) → State → Prop
  | start (s) : Run q extra s [] s
  | extend {s t xs b e} : Run q extra s xs t → Accepted q t b e → extra t b →
      Run q extra s (xs ++ [(b,e)]) (advance t b)

theorem remove_extra {q rule s xs t} (run : Run q rule s xs t) :
    Run q unrestricted s xs t := by
  induction run with
  | start => exact .start _
  | extend _ hm _ ih => exact .extend ih hm trivial

theorem all_prefixes_sound {q rule s xs t} (hq : 2^254 ≤ q) (hs : Sound s)
    (run : Run q rule s xs t) : Sound t := by
  induction run with
  | start => exact hs
  | extend _ hm _ ih => exact step_sound hq ih hm

theorem backed {s} (hs : Sound s) :
    s.outstanding ≤ s.pools.stock ∧ s.pools.stock ≤ capacity := by
  have hp := hs.priorBound
  have hc := hs.currentBound
  have valid := hs.valid.2.1
  unfold State.outstanding
  unfold Pools.stock at *
  omega

/-- The supply theorem for the larger acceptance set with no graph gate. -/
theorem without_graph {q xs t} (hq : 2^254 ≤ q)
    (run : Run q unrestricted initial xs t) :
    t.outstanding ≤ t.pools.stock ∧ t.pools.stock ≤ capacity :=
  backed (all_prefixes_sound hq initial_sound run)

theorem across_strands {chains : List State} (eight : chains.length = 8)
    (hs : ∀ s ∈ chains, Sound s) :
    total State.outstanding chains ≤ 1475739525896 := by
  have h := total_bound State.outstanding chains capacity (fun s mem =>
    Nat.le_trans (backed (hs s mem)).1 (backed (hs s mem)).2)
  rwa [eight, network_capacity] at h

end Xad
