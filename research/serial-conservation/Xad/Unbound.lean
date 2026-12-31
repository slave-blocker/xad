import Xad.Bootstrap

/-! A counterexample if fresh serial names can be chosen independently
of the source. It changes no output sums and uses a reachable parent.
The weakened checker is explicitly separate from Verified and Accepted. -/
namespace Xad.Examples

def relabel (p : Pick) := { p with stamp := p.source.tag }
def rebound (p : Payment) :=
  { p with old := p.old.map relabel, current := p.current.map relabel }

/-- Weakening only one link. All arithmetic and all selected membership
checks must still hold. Distinctness and freshness test the supplied tags. -/
structure Unbound (q : Nat) (s : State) (b : Block) (earned : Nat) : Prop where
  publicCheck : Monetary s.pools b.master earned
  localCheck : ∀ p ∈ b.payments, Local q s.prior.issued s.current.issued (rebound p)
  distinct : b.tags.Nodup
  fresh : ∀ t ∈ b.tags, t ∉ s.marks
  moved : b.master.moved = b.batch.moved
  fees : b.master.fees = b.batch.fee
  burn : b.master.burn = b.batch.burn
  payout : value b.rewards + b.master.burn = b.master.issue + b.master.fees

def aliasPay : Payment := { splitPayment 0 leftOK with current := [pick 16] }
def aliasBlock : Block :=
  ⟨proposal62, aliasPay :: paymentsFor leftOK,
    (⟨2100, .serial 2100, 16502⟩ : Coin) ::
      (List.range 15).map (fun i => (⟨2101+i, .serial (2101+i), 16501⟩ : Coin))⟩

def ready (stock : List Coin) : State := ⟨before62, emptyStock, ⟨stock,stock⟩, [], []⟩

theorem alias_picks : aliasBlock.picks = pick 16 :: picks 16 := by rfl

theorem alias_distinct : aliasBlock.tags.Nodup := by
  rw [Block.tags, alias_picks, stamps, List.map_cons]
  refine List.nodup_cons.mpr ⟨?_, fresh_labels 16⟩
  intro mem
  obtain ⟨p,hp,equal⟩ := List.mem_map.mp mem
  obtain ⟨i,hi,rfl⟩ := List.mem_map.mp hp
  have lt := List.mem_range.mp hi
  change Tag.serial i = .serial 16 at equal
  have := Tag.serial.inj equal
  omega

theorem alias_unmatched : ¬ Feasible (aliasBlock.picks.map Pick.row) := by
  rw [alias_picks, List.map_cons, same_rows]
  exact seventeenth_impossible

theorem rebound_split {i : Nat} (hi : i < 16) :
    rebound (splitPayment i leftOK) = splitPayment i leftOK := by
  simp [splitPayment, rebound, relabel, pick, boot, Nat.mod_eq_of_lt hi]

theorem weakened_accepts {q : Nat} {cs : List Coin} (issue : ∀ j, j < 16 → boot j ∈ cs) :
    Unbound q (ready cs) aliasBlock 0 := by
  have fields := batch_info (ps := aliasBlock.payments) (by
    intro p hp
    rcases List.mem_cons.mp hp with rfl | rest
    · exact ⟨rfl,rfl,rfl⟩
    rcases List.mem_cons.mp rest with rfl | ht
    · exact ⟨rfl,rfl,rfl⟩
    obtain ⟨i,_,rfl⟩ := List.mem_map.mp ht
    exact ⟨rfl,rfl,rfl⟩)
  have first := good_split q issue (i := 0) (by decide)
    both_possible.2.2.2.1 both_possible.1
  refine ⟨independent_rejection.1, ?_, alias_distinct, by simp [ready, State.marks],
     fields.1.symm, ?_, fields.2.2.symm, ?_⟩
  · intro p hp
    rcases List.mem_cons.mp hp with rfl | rest
    · exact first
    rcases List.mem_cons.mp rest with rfl | ht
    · exact first
    obtain ⟨i,hi,rfl⟩ := List.mem_map.mp ht
    have lt := List.mem_range.mp hi
    rw [rebound_split (by omega)]
    exact good_split q issue (by omega) both_possible.2.2.2.1 both_possible.1
  · rw [Block.batch, fields.2.1]
    simp [aliasBlock, proposal62, paymentsFor]
  · simp only [aliasBlock, value, total_cons, total_map]
    decide

theorem boot_ids (n : Nat) :
    (initialCoins n).Nodup ∧ (∀ c ∈ initialCoins n, c.slot < 16*n) ∧
    value (initialCoins n) = n*264000 := by
  induction n with
  | zero => simp [initialCoins, value]
  | succ n ih =>
    obtain ⟨nd,prior,hv⟩ := ih
    rw [initialCoins]
    refine ⟨List.pairwise_append.mpr ⟨nd, ?_, ?_⟩, ?_, ?_⟩
    · apply List.pairwise_map.mpr
      apply List.Pairwise.imp _ (List.nodup_range 16)
      intro a b diff eq
      have slot := congrArg Coin.slot eq
      change 16*n + a = 16*n + b at slot
      exact diff (by omega)
    · intro a ha b hb eq
      obtain ⟨i,_,rfl⟩ := List.mem_map.mp hb
      have lt := prior a ha
      rw [eq] at lt
      change 16*n + i < 16*n at lt
      omega
    · intro c hc
      rcases List.mem_append.mp hc with left | right
      · have := prior c left
        omega
      · obtain ⟨i,hi,rfl⟩ := List.mem_map.mp right
        have := List.mem_range.mp hi
        change 16*n + i < 16*(n+1)
        omega
    · have eq := payout_boot n
      unfold value at hv eq ⊢
      rw [total_append, hv, eq]
      omega

theorem alias_debits {cs : List Coin} (nd : cs.Nodup) (funded : ring ⊆ cs) :
    value (debit cs (selected aliasBlock.picks)) + 264000 = value cs := by
  have shape : selected aliasBlock.picks = boot 0 :: ring := by rw [alias_picks]; rfl
  have split : ring = boot 0 :: (List.range 15).map (fun i => boot (i+1)) := by rfl
  have duplicate : debit cs (boot 0 :: ring) = debit cs ring := by
    rw [split, debit, debit, List.erase_of_not_mem (nd.not_mem_erase (a := boot 0))]
    rfl
  have unique : ring.Nodup := by
    apply List.pairwise_map.mpr
    exact List.Pairwise.imp (fun ne eq => ne (congrArg Coin.slot eq)) (List.nodup_range 16)
  have amount : value ring = 264000 := by decide
  rw [shape, duplicate, ← amount]
  exact debit_exact funded unique

theorem alias_minted : value aliasBlock.minted = 17 * 16499 + 264000 + 17 := by decide

theorem actual_excess {cs : List Coin} (nd : cs.Nodup) (funded : ring ⊆ cs)
    (hv : value cs = 61 * 264000) :
    (advance (ready cs) aliasBlock).outstanding =
      (finish before62 proposal62).stock + 16500 := by
  have charge := alias_debits nd funded
  have new := alias_minted
  have shape : aliasBlock.batch.old = [] := by rfl
  have current : aliasBlock.batch.current = aliasBlock.picks := by
    rw [Block.picks, shape, List.nil_append]
  have noCut : ¬aliasBlock.master.seal := by decide
  have backing : (finish before62 proposal62).stock = 62 * 264000 := by decide
  have empty : value (debit [] (selected aliasBlock.batch.old)) = 0 := by rw [shape]; rfl
  have append : ∀ a b, value (a ++ b) = value a + value b :=
    fun a b => total_append Coin.atoms a b
  simp only [advance, if_neg noCut, State.outstanding, remainingOld, remainingNow,
    ready, emptyStock, empty, current, Nat.zero_add, append, backing]
  omega

/-- This is a path under the weakened rule only. The real local rule and
the distinct-source gate each rule out its last block independently. -/
theorem unbound_counterexample {q : Nat} (hq : 2^254 ≤ q) :
    ∃ xs, Run q unrestricted initial xs (bootstrap 61) ∧
    Unbound q (bootstrap 61) aliasBlock 0 ∧
    ¬Accepted q (bootstrap 61) aliasBlock 0 ∧
    ¬Feasible (aliasBlock.picks.map Pick.row) ∧
    (advance (bootstrap 61) aliasBlock).outstanding =
      (finish before62 proposal62).stock + 16500 := by
  obtain ⟨xs, prev⟩ := bootstrap_path q (show 61 ≤ 61 by decide)
  have issue : ∀ j, j < 16 → boot j ∈ initialCoins 61 :=
    fun _ hj => first_issued hj (by decide)
  obtain ⟨nd,_,mass⟩ := boot_ids 61
  refine ⟨xs,prev,weakened_accepts issue,fun accepted =>
    alias_unmatched (accepted_matching hq accepted),alias_unmatched,?_⟩
  apply actual_excess nd _ mass
  intro c hc
  obtain ⟨i,hi,rfl⟩ := List.mem_map.mp hc
  exact issue i (List.mem_range.mp hi)

end Xad.Examples
