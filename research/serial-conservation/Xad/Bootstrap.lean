import Xad.Observation
import Xad.Verification

/-! Non-vacuity and rejection at the first mature subsidy.
Build 60 successive masters from genesis and spend the 16 first shares
in a single block. These examples use actual atom values. -/
namespace Xad.Examples

def awards (n : Nat) := (List.range 16).map (fun i => boot (16 * n + i))
def initialCoins : Nat → List Coin
  | 0 => []
  | n + 1 => initialCoins n ++ awards n

def bootstrap (n : Nat) : State :=
  let inventory : Inventory := ⟨initialCoins n, initialCoins n⟩
  ⟨⟨n, 0, n * 264000⟩, emptyStock, inventory, [], []⟩

def mining (n : Nat) : Block :=
  ⟨⟨n + 1, n * 264000, 0, 0, 0, 0, (n + 1) * 264000⟩, [], awards n⟩

theorem payout_boot (n : Nat) : value (awards n) = 264000 := by
  simp only [value, awards, total_map, boot]
  decide

theorem no_cut {n} (small : n < 61) : ¬(mining n).master.seal := by
  change ¬(n+1) % period = 0
  rw [Nat.mod_eq_of_lt (by unfold period; omega)]
  omega

theorem advance_boot {n} (small : n < 61) :
    advance (bootstrap n) (mining n) = bootstrap (n+1) := by
  simp only [advance, finish, if_neg (no_cut small)]
  rfl

theorem public_boot {n} (small : n < 61) :
    Monetary (bootstrap n).pools (mining n).master 0 := by
  have before : n < 2 * period := by unfold period; omega
  have after : n + 1 < 2 * period := by unfold period; omega
  have next : n ≠ 7 * period := by unfold period; omega
  simp only [Monetary, finish, if_neg (no_cut small)]
  simp [bootstrap, mining, nextHeight, next, Pools.stock, Master.issue, subsidy,
    miningReserve, before, after, Nat.le_of_lt after]
  unfold capacity period
  omega

theorem mine_ok {q n} (small : n < 61) : Accepted q (bootstrap n) (mining n) 0 := by
  have rate : subsidy (n + 1) = 264000 := by
    simp [subsidy, show n+1 ≤ 2 * period by unfold period; omega]
  exact ⟨public_boot small, by simp [mining],
    by simp [mining, Block.tags, Block.picks, Block.batch, stamps, collect, emptyPayment],
    by simp [mining, Block.tags, Block.picks, Block.batch, stamps, collect, emptyPayment],
    rfl, rfl, rfl, by simp [mining, Master.issue, rate, payout_boot]⟩

theorem bootstrap_path (q : Nat) {n : Nat} (small : n ≤ 61) :
    ∃ xs, Run q unrestricted initial xs (bootstrap n) := by
  induction n with
  | zero => exact ⟨[], .start _⟩
  | succ n ih =>
    obtain ⟨xs, prev⟩ := ih (by omega)
    have lt : n < 61 := by omega
    rw [← advance_boot lt]
    exact ⟨_, .extend prev (mine_ok lt) trivial⟩

theorem first_issued {i : Nat} (hi : i < 16) {n : Nat} (positive : 0 < n) :
    boot i ∈ initialCoins n := by
  induction n with
  | zero => omega
  | succ n ih =>
    rw [initialCoins]
    cases n with
    | zero => exact List.mem_append.mpr (.inr (List.mem_map.mpr ⟨i, List.mem_range.mpr hi, by simp⟩))
    | succ k => exact List.mem_append.mpr (.inl (ih (by omega)))

theorem good_split {w : Split} {i : Nat} (q : Nat) {cs : List Coin} (issue : ∀ j, j < 16 → boot j ∈ cs) (hi : i < 16)
    (range : w.positive) (bal : w.balanced) :
    Local q [] cs (splitPayment i w) := by
  have bound : (pick i).bound := by
    simp only [pick, Pick.bound, Nat.mod_eq_of_lt hi]
    exact ⟨List.mem_map.mpr ⟨i, List.mem_range.mpr hi, rfl⟩, rfl⟩
  have mem := issue i hi
  refine ⟨by simp [splitPayment, Bound], ?_, by simp [selected, splitPayment], ?_,
    by simp [splitPayment, selected], ?_, ?_, by simp [splitPayment], by simp [splitPayment],
    by simp [splitPayment, capacity], by simp [splitPayment], rfl, ?_⟩
  · simpa only [Bound, splitPayment, List.mem_singleton, forall_eq] using bound
  · simpa [splitPayment, selected, pick, Nat.mod_eq_of_lt hi] using mem
  · simp [selected, splitPayment, pick, boot, capacity]
  · obtain ⟨_, _, ha, hb⟩ := range
    simp [splitPayment, child, ha, hb]
  · simp [Payment.inOld, Payment.inNow, Payment.credit, value, selected, splitPayment,
      pick, boot, child, show w.left + w.right + 1 = 16500 from bal]

def mature (cs : List Coin) : State := ⟨before61, emptyStock, ⟨cs,cs⟩, [], []⟩

theorem batch_info {ps : List Payment}
    (info : ∀ p ∈ ps, p.moved = 0 ∧ p.fee = 1 ∧ p.burn = 0) :
    (collect ps).moved = 0 ∧ (collect ps).fee = ps.length ∧ (collect ps).burn = 0 := by
  induction ps with
  | nil => exact ⟨rfl,rfl,rfl⟩
  | cons p ps ih =>
    obtain ⟨m,f,b⟩ := info p (by simp)
    obtain ⟨ms,fs,bs⟩ := ih (fun t ht => info t (by simp [ht]))
    simp [collect, join, m, f, b, ms, fs, bs, Nat.add_comm]

theorem paid_on {q : Nat} {w : Split} {cs : List Coin} (issue : ∀ j, j < 16 → boot j ∈ cs)
    (range : w.positive) (bal : w.balanced) :
    Accepted q (mature cs) (blockFor w) 0 := by
  have details := batch_info (ps := (blockFor w).payments) (by
    intro p hp
    rcases List.mem_cons.mp hp with eq | ht
    · subst p
      exact ⟨rfl,rfl,rfl⟩
    · obtain ⟨i, _, rfl⟩ := List.mem_map.mp ht
      exact ⟨rfl,rfl,rfl⟩)
  refine ⟨one_atom.1, ?_, ?_, ?_, details.1.symm, ?_, details.2.2.symm, ?_⟩
  · intro p hp
    rcases List.mem_cons.mp hp with eq | ht
    · subst p
      exact good_split q issue (by decide) range bal
    · obtain ⟨i, hi, rfl⟩ := List.mem_map.mp ht
      have lt := List.mem_range.mp hi
      exact good_split q issue (by omega) both_possible.2.2.2.1 both_possible.1
  · have eq : (blockFor w).tags = stamps (picks 16) := (observed_rows w).2.1
    rw [eq]
    exact fresh_labels 16
  · simp [mature, State.marks]
  · unfold Block.batch
    rw [details.2.1]
    simp [blockFor, paymentsFor, proposal61]
  · simp only [blockFor, value, total_map]
    decide

theorem paid_ok {q : Nat} {w : Split} (range : w.positive) (bal : w.balanced) :
    Accepted q (bootstrap 60) (blockFor w) 0 :=
  paid_on (cs := initialCoins 60) (fun _ hi => first_issued hi (by decide)) range bal

theorem paid_path (q : Nat) {w : Split} (range : w.positive) (bal : w.balanced) :
    ∃ xs, Run q unrestricted initial (xs ++ [(blockFor w, 0)])
      (advance (bootstrap 60) (blockFor w)) := by
  obtain ⟨xs, prev⟩ := bootstrap_path q (show 60 ≤ 61 by decide)
  exact ⟨xs, .extend prev (paid_ok range bal) trivial⟩

/-- Both healthy splits actually pass the local model on a reachable
parent. With the very same parent its one-atom excess cannot pass. -/
theorem reachable_separation {q : Nat} (hq : 2^254 ≤ q) :
    ∃ xs, Run q unrestricted initial xs (bootstrap 60) ∧
      Accepted q (bootstrap 60) (blockFor leftOK) 0 ∧
      Accepted q (bootstrap 60) (blockFor rightOK) 0 ∧
      ¬ Accepted q (bootstrap 60) (blockFor extra) 0 := by
  obtain ⟨xs, prev⟩ := bootstrap_path q (show 60 ≤ 61 by decide)
  obtain ⟨a, b, _, pa, pb, _⟩ := both_possible
  refine ⟨xs, prev, paid_ok pa a, paid_ok pb b, ?_⟩
  intro bad
  have localEq := (bad.localCheck (splitPayment 0 extra) (List.mem_cons.mpr (.inl rfl))).payment
  exact exact_amount_rejects_extra hq localEq

end Xad.Examples
