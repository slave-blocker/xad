import Xad.Arithmetic

/-! The selected credit is a mathematical witness. A node need not learn its
slot. The tag is the canonical debit serial or an explicit swap lock ID. -/
namespace Xad

inductive Tag
  | serial (code : Nat)
  | lock (slot : Nat)
  deriving DecidableEq, Repr

structure Coin where
  slot : Nat
  tag : Tag
  atoms : Nat
  deriving DecidableEq, Repr

def value := total Coin.atoms

structure Pick where
  row : List Coin
  source : Coin
  stamp : Tag
  deriving DecidableEq, Repr

/-- Only the selected position is relevant to the supply proof. The actual
validator also checks all decoys, ages, strand and period. -/
def Pick.bound (p : Pick) := p.source ∈ p.row ∧ p.stamp = p.source.tag

def selected (ps : List Pick) := ps.map Pick.source
def stamps (ps : List Pick) := ps.map Pick.stamp

def Bound (ps : List Pick) := ∀ p ∈ ps, p.bound

theorem markers_agree {ps} (h : Bound ps) :
    stamps ps = (selected ps).map Coin.tag := by
  unfold stamps selected
  rw [List.map_map]
  exact List.map_congr_left (fun p hp => (h p hp).2)

theorem distinct_of_map {α β} {f : α → β} {xs : List α}
    (h : (xs.map f).Nodup) : xs.Nodup := by
  unfold List.Nodup at *
  apply List.Pairwise.imp _ (List.pairwise_map.mp h)
  intro x y diff same
  exact diff (congrArg f same)

theorem no_double_debit {ps} (bound : Bound ps) (fresh : (stamps ps).Nodup) :
    (selected ps).Nodup := by
  rw [markers_agree bound] at fresh
  exact distinct_of_map fresh

/-- An extensional matching. The rows can overlap arbitrarily. -/
inductive Fits : List (List Coin) → List Coin → Prop
  | nil : Fits [] []
  | cons {r rs c cs} : c ∈ r → Fits rs cs → Fits (r :: rs) (c :: cs)

def Feasible (rows : List (List Coin)) :=
  ∃ cs, Fits rows cs ∧ cs.Nodup

theorem picks_fit {ps} (bound : Bound ps) :
    Fits (ps.map Pick.row) (selected ps) := by
  induction ps with
  | nil => exact .nil
  | cons p ps ih =>
    exact .cons (bound p (by simp)).1 (ih (fun q hq => bound q (by simp [hq])))

theorem matching_follows {ps} (bound : Bound ps) (fresh : (stamps ps).Nodup) :
    Feasible (ps.map Pick.row) :=
  ⟨selected ps, picks_fit bound, no_double_debit bound fresh⟩

/-- With canonical records, the distinct choices are distinct output IDs. -/
theorem distinct_positions {ps} (bound : Bound ps) (fresh : (stamps ps).Nodup)
    (canonical : ∀ a ∈ selected ps, ∀ b ∈ selected ps, a.slot = b.slot → a.tag = b.tag) :
    ((selected ps).map Coin.slot).Nodup := by
  rw [markers_agree bound] at fresh
  unfold List.Nodup at *
  apply List.pairwise_map.mpr
  apply List.Pairwise.imp_of_mem _ (List.pairwise_map.mp fresh)
  intro a b ha hb ne eq
  exact ne (canonical a ha b hb eq)

/-- A unique overlap identifies a repeated selected record only when equal
tags also identify one record across the two rows. -/
theorem unique_intersection {p q : Pick} {b : Coin}
    (hp : p.bound) (hq : q.bound) (same : p.stamp = q.stamp)
    (unique : ∀ x ∈ p.row, ∀ y ∈ q.row, x.tag = y.tag → x = y)
    (only : ∀ c ∈ p.row, c ∈ q.row → c = b) :
    p.source = b ∧ q.source = b := by
  have eq := unique _ hp.1 _ hq.1 (hp.2.symm.trans (same.trans hq.2))
  have hb := only p.source hp.1 (by rw [eq]; exact hq.1)
  exact ⟨hb, eq.symm.trans hb⟩

/-- Ghost bookkeeping removes the one actually charged record. Merely
sharing a tag never entitles a second debit, even if it strands a coin. -/
def debit (stock : List Coin) : List Coin → List Coin
  | [] => stock
  | x :: xs => debit (stock.erase x) xs

theorem erase_value {c : Coin} {xs : List Coin} (h : c ∈ xs) :
    value (xs.erase c) + c.atoms = value xs := by
  unfold value
  induction xs with
  | nil => simp at h
  | cons a xs ih =>
    by_cases ha : a = c
    · subst a
      rw [List.erase_cons_head, total_cons, Nat.add_comm]
    · have ht := (List.mem_cons.mp h).resolve_left (Ne.symm ha)
      rw [List.erase_cons_tail (by simpa using ha), total_cons, total_cons]
      have := ih ht
      omega

theorem rest_available {α} [DecidableEq α] {x : α} {xs ys : List α}
    (sub : x :: xs ⊆ ys) (fresh : x ∉ xs) : xs ⊆ ys.erase x := by
  intro y hy
  have ne : y ≠ x := fun eq => fresh (eq ▸ hy)
  exact (List.mem_erase_of_ne ne).mpr (sub (List.mem_cons.mpr (.inr hy)))

theorem debit_exact {stock xs : List Coin} (sub : xs ⊆ stock) (distinct : xs.Nodup) :
    value (debit stock xs) + value xs = value stock := by
  induction xs generalizing stock with
  | nil => simp [debit, value]
  | cons c xs ih =>
    obtain ⟨fresh, nd⟩ := List.nodup_cons.mp distinct
    have once := erase_value (sub (List.mem_cons.mpr (.inl rfl)))
    have more := ih (rest_available sub fresh) nd
    change value (debit (stock.erase c) xs) + (c.atoms + value xs) = value stock
    omega

/-- A Hall inequality for any subfamily and any list covering its candidates. -/
theorem distinct_count {α} [DecidableEq α] {xs ys : List α}
    (sub : xs ⊆ ys) (nd : xs.Nodup) : xs.length ≤ ys.length := by
  induction xs generalizing ys with
  | nil => simp
  | cons x xs ih =>
    obtain ⟨hn, ht⟩ := List.nodup_cons.mp nd
    have hy : x ∈ ys := sub (by simp)
    have hlen := ih (rest_available sub hn) ht
    rw [List.length_erase_of_mem hy] at hlen
    have := List.length_pos_of_mem hy
    simp only [List.length_cons]
    omega

theorem fits_covered {rs cs pool} (hf : Fits rs cs)
    (cover : ∀ r ∈ rs, r ⊆ pool) :
    rs.length = cs.length ∧ cs ⊆ pool := by
  induction hf with
  | nil => simp
  | @cons r rs c cs member _ ih =>
    obtain ⟨len, sub⟩ := ih (fun row hv => cover row (by simp [hv]))
    refine ⟨by simp [len], ?_⟩
    intro x hx
    rcases List.mem_cons.mp hx with eq | ht
    · subst x
      exact cover r (by simp) member
    · exact sub ht

theorem hall_bound {rs pool} (ok : Feasible rs)
    (cover : ∀ r ∈ rs, r ⊆ pool) : rs.length ≤ pool.length := by
  obtain ⟨cs, fits, nd⟩ := ok
  obtain ⟨length, sub⟩ := fits_covered fits cover
  exact length ▸ distinct_count sub nd

/-- Any subset of the chosen inputs from one origin draws at most the
entire value issued there. This includes two different children of a split. -/
theorem shared_budget {ps origin} (h : Bound ps) (fresh : (stamps ps).Nodup)
    (sub : selected ps ⊆ origin) : value (selected ps) ≤ value origin := by
  have := debit_exact sub (no_double_debit h fresh)
  omega

/-- Spent markers can be indexed by spending period. Ghost unspent sets
retain every debit that is still individually redeemable. -/
def Covered (issued unspent : List Coin) (marks : List Tag) : Prop :=
  ∀ c ∈ issued, c ∈ unspent ∨ c.tag ∈ marks

theorem still_or_charged {c : Coin} {xs stock} (h : c ∈ stock) :
    c ∈ debit stock xs ∨ c ∈ xs := by
  induction xs generalizing stock with
  | nil => exact .inl h
  | cons a xs ih =>
    by_cases eq : c = a
    · exact .inr (by simp [eq])
    rcases ih ((List.mem_erase_of_ne eq).mpr h) with live | spent
    · exact .inl live
    · exact .inr (by simp [spent])

theorem debit_covered {issued left marks ps extra} (cov : Covered issued left marks)
    (bound : Bound ps) (prev : marks ⊆ extra) (new : stamps ps ⊆ extra) :
    Covered issued (debit left (selected ps)) extra := by
  intro c hc
  rcases cov c hc with active | old
  · rcases still_or_charged (xs := selected ps) active with live | paid
    · exact .inl live
    · apply Or.inr
      apply new
      rw [markers_agree bound]
      exact List.mem_map.mpr ⟨c, paid, rfl⟩
  · exact .inr (prev old)

theorem issued_covered {issued left marks} (cov : Covered issued left marks) (more) :
    Covered (issued ++ more) (left ++ more) marks := by
  intro c hc
  rcases List.mem_append.mp hc with old | new
  · rcases cov c old with live | spent
    · exact .inl (List.mem_append.mpr (.inl live))
    · exact .inr spent
  · exact .inl (List.mem_append.mpr (.inr new))

def scaled (gross : Nat) (c : Coin) : Coin := { c with atoms := cutAmount gross c.atoms }

theorem scale_covered {issued left marks} (cov : Covered issued left marks) (gross) :
    Covered (issued.map (scaled gross)) (left.map (scaled gross)) marks := by
  intro c hc
  obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hc
  rcases cov x hx with live | spent
  · exact .inl (List.mem_map.mpr ⟨x, live, rfl⟩)
  · exact .inr spent

end Xad
