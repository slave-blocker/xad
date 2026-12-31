import Xad.Ledger

/-! Retained input rows and selected funding witnesses across block
boundaries. The log is reconstructed from the block list, never supplied
by an oracle. A cut retains the rows spent in the sealing period. -/
namespace Xad

structure Log where
  older : List Pick
  recent : List Pick

def Log.all (log : Log) := log.older ++ log.recent

def record (log : Log) (entry : Block × Nat) : Log :=
  let now := log.recent ++ entry.1.picks
  if entry.1.master.seal then ⟨now, []⟩ else ⟨log.older, now⟩

def history (xs : List (Block × Nat)) := xs.foldl record ⟨[], []⟩

structure Accurate (s : State) (log : Log) : Prop where
  old : stamps log.older = s.olderMarks
  new : stamps log.recent = s.recentMarks
  earlier : Bound log.older
  later : Bound log.recent
  once : s.marks.Nodup

theorem Accurate.names {s log} (h : Accurate s log) : stamps log.all = s.marks := by
  simp only [Log.all, State.marks, stamps, List.map_append]
  change stamps log.older ++ stamps log.recent = _
  rw [h.old, h.new]

theorem batch_bound {q s b e} (hq : 2^254 ≤ q) (h : Accepted q s b e) :
    Bound b.picks := by
  have bal : Balanced s.prior.issued s.current.issued b.batch := block_balance hq h.localCheck
  exact bound_append bal.linksOld bal.linksNow

theorem new_names {q s b e} (h : Accepted q s b e) (old : s.marks.Nodup) :
    (s.marks ++ b.tags).Nodup := by
  apply List.pairwise_append.mpr
  refine ⟨old, h.distinct, ?_⟩
  intro x hx y hy same
  exact h.fresh y hy (same ▸ hx)

theorem advance_log {q s b e log} (hq : 2^254 ≤ q)
    (prev : Accurate s log) (h : Accepted q s b e) :
    Accurate (advance s b) (record log (b, e)) := by
  have names : stamps (log.recent ++ b.picks) = s.recentMarks ++ b.tags := by
    unfold stamps
    rw [List.map_append]
    exact congrArg (· ++ b.tags) prev.new
  have later := bound_append prev.later (batch_bound hq h)
  have once := new_names h prev.once
  rw [State.marks, List.append_assoc] at once
  by_cases cut : b.master.seal
  · simp only [advance, record, if_pos cut]
    refine ⟨names, rfl, later, by simp [Bound], ?_⟩
    simpa only [State.marks, List.append_nil] using (List.pairwise_append.mp once).2.1
  · simp only [advance, record, if_neg cut]
    exact ⟨prev.old, names, prev.earlier, later, once⟩

theorem history_accurate {q rule xs t} (hq : 2^254 ≤ q)
    (run : Run q rule initial xs t) : Accurate t (history xs) := by
  induction run with
  | start =>
    constructor <;> simp [initial, history, stamps, Bound, State.marks]
  | extend _ hm _ ih =>
    simp only [history, List.foldl_append, List.foldl_cons, List.foldl_nil]
    exact advance_log hq ih hm

def candidateRows (xs : List (Block × Nat)) (b : Block) :=
  (history xs).all ++ b.picks

/-- Pre-cut result. Old rows are still present when the candidate is tested. -/
theorem whole_window {q rule xs s b e} (hq : 2^254 ≤ q)
    (run : Run q rule initial xs s) (h : Accepted q s b e) :
    Bound (candidateRows xs b) ∧ (stamps (candidateRows xs b)).Nodup := by
  have prev := history_accurate hq run
  refine ⟨bound_append (bound_append prev.earlier prev.later) (batch_bound hq h), ?_⟩
  have eq : stamps (candidateRows xs b) = s.marks ++ b.tags := by
    unfold candidateRows stamps
    rw [List.map_append]
    exact congrArg (· ++ b.tags) prev.names
  rw [eq]
  exact new_names h prev.once

/-- For every subfamily, its actual funding is a simultaneous matching.
Capacities here are expressed in the effective units of the chosen records. -/
theorem window_subfamily {q rule xs s b e ps} (hq : 2^254 ≤ q)
    (run : Run q rule initial xs s) (h : Accepted q s b e)
    (sub : ps.Sublist (candidateRows xs b)) :
    Feasible (ps.map Pick.row) ∧
    (∀ pool, (∀ row ∈ ps.map Pick.row, row ⊆ pool) → ps.length ≤ pool.length) ∧
    (∀ origin, selected ps ⊆ origin → value (selected ps) ≤ value origin) := by
  obtain ⟨links, names⟩ := whole_window hq run h
  have links' : Bound ps := fun p hp => links p (sub.subset hp)
  have names' : (stamps ps).Nodup := names.sublist (sub.map Pick.stamp)
  have fits := matching_follows links' names'
  exact ⟨fits, fun _ cover => by simpa using hall_bound fits cover,
    fun _ => shared_budget links' names'⟩

/-- The extra gate asks only whether all unfiltered input rows have a
distinct assignment. It makes no claim about a specific search algorithm. -/
inductive Matched (q : Nat) : List (Block × Nat) → State → Prop
  | start : Matched q [] initial
  | extend {xs s b e} : Matched q xs s → Accepted q s b e →
      Feasible ((candidateRows xs b).map Pick.row) →
      Matched q (xs ++ [(b,e)]) (advance s b)

theorem matching_gate_iff {q xs s} (hq : 2^254 ≤ q) :
    Matched q xs s ↔ Run q unrestricted initial xs s := by
  constructor
  · intro run
    induction run with
    | start => exact .start _
    | extend _ h _ ih => exact .extend ih h trivial
  · intro run
    induction run with
    | start => exact .start
    | extend prev h _ ih =>
      obtain ⟨bound, fresh⟩ := whole_window hq prev h
      exact .extend ih h (matching_follows bound fresh)

theorem advance_pools (s b) : (advance s b).pools = finish s.pools b.master := by
  simp only [advance]
  split <;> rfl

/-- Project any accepted path to a public replay of exactly those masters. -/
theorem extract_public {q rule s xs t} (run : Run q rule s xs t) :
    ∃ issued removed, PublicRun s.pools (xs.map (fun entry => (entry.1.master, entry.2)))
      t.pools issued removed := by
  induction run with
  | start => exact ⟨_, _, .start _⟩
  | extend _ hm _ ih =>
    obtain ⟨_, _, prev⟩ := ih
    rw [List.map_append, advance_pools]
    exact ⟨_, _, .extend prev hm.publicCheck⟩

theorem end_to_end {q xs t} (hq : 2^254 ≤ q)
    (run : Run q unrestricted initial xs t) :
    Matched q xs t ∧ t.outstanding ≤ t.pools.stock ∧ t.pools.stock ≤ capacity ∧
    ∃ issued removed, PublicRun genesis (xs.map (fun entry => (entry.1.master, entry.2)))
      t.pools issued removed ∧ issued = t.pools.stock + removed := by
  obtain ⟨issued, removed, pub⟩ := extract_public run
  obtain ⟨paid, cap⟩ := without_graph hq run
  exact ⟨(matching_gate_iff hq).mpr run, paid, cap, issued, removed, pub,
    by simpa [initial, genesis, Pools.stock] using (public_history pub).1⟩

end Xad
