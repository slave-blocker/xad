import Xad.Verification

/-! Executable arithmetic replay, state preservation on rejection and
the local accounting alarm. Only the public pool projection is modeled.
A replay starts from a previously validated boundary. -/
namespace Xad

def takeStep (s : Option Pools) (entry : Master × Nat) : Option Pools :=
  s.bind (fun p => propose p entry.1 entry.2)

def replay (s : Pools) (xs : List (Master × Nat)) :=
  xs.foldl takeStep (some s)

theorem replay_append (s : Pools) (xs : List (Master × Nat)) (m : Master) (e : Nat) :
    replay s (xs ++ [(m,e)]) = (replay s xs).bind (fun p => propose p m e) := by
  simp only [replay, List.foldl_append, List.foldl_cons, List.foldl_nil, takeStep]

theorem replay_valid {s xs t issued removed} (run : PublicRun s xs t issued removed) :
    replay s xs = some t := by
  induction run with
  | start => rfl
  | extend _ hm ih =>
    rw [replay_append, ih]
    exact (accepts_iff _ _ _).mpr hm

theorem replay_iff {s xs t} :
    replay s xs = some t ↔ ∃ issued removed, PublicRun s xs t issued removed := by
  constructor
  · intro ok
    have represented : ∃ ys : List (Master × Nat), xs = ys.reverse :=
      ⟨xs.reverse, (List.reverse_reverse _).symm⟩
    obtain ⟨ys, rfl⟩ := represented
    induction ys generalizing t with
    | nil =>
      change some s = some t at ok
      cases ok
      exact ⟨_, _, .start _⟩
    | cons entry ys ih =>
      rw [List.reverse_cons] at ok ⊢
      obtain ⟨m,e⟩ := entry
      rw [replay_append] at ok
      cases prev : replay s ys.reverse with
      | none => simp [prev] at ok
      | some p =>
        obtain ⟨_, _, path⟩ := ih prev
        rw [prev] at ok
        change propose p m e = some t at ok
        unfold propose at ok
        split at ok
        · next h =>
          cases ok
          exact ⟨_, _, .extend path h⟩
        · contradiction
  · rintro ⟨_, _, run⟩
    exact replay_valid run

/-- A false proposal leaves the current state intact. It cannot itself
stop the node. -/
def tryMaster (p : Pools) (m : Master) (e : Nat) : Pools :=
  (propose p m e).getD p

theorem refused_unchanged {p m e} (bad : ¬Monetary p m e) : tryMaster p m e = p := by
  rw [tryMaster, (rejected_iff _ _ _).mpr bad]
  rfl

theorem next_can_succeed {p m e m' e'} (bad : ¬Monetary p m e) (good : Monetary p m' e') :
    propose (tryMaster p m e) m' e' = some (finish p m') := by
  rw [refused_unchanged bad]
  exact (accepts_iff _ _ _).mpr good

theorem committed_excess {s xs t i r} (run : PublicRun s xs t i r)
    {m e} (excess : t.current + m.moved + m.issue < m.created + m.burn) :
    replay s (xs ++ [(m,e)]) = none := by
  rw [replay_append, replay_valid run]
  change propose t m e = none
  apply (rejected_iff _ _ _).mpr
  intro valid
  obtain ⟨_, _, _, _, carry, _, _, _, _, eq, _⟩ := valid
  omega

/-- Matching tip means the notice concerns exactly the locally retained
branch. The peer must independently reproduce a mismatch. -/
def alarm (sameTip : Bool) (start : Pools) (xs : List (Master × Nat)) (cached : Pools) : Bool :=
  sameTip && decide (replay start xs ≠ some cached)

theorem alarm_iff {sameTip s xs cached} :
    alarm sameTip s xs cached = true ↔
      sameTip = true ∧ ¬∃ i r, PublicRun s xs cached i r := by
  simp [alarm, ← replay_iff]

theorem healthy_no_alarm {s xs t i r} (run : PublicRun s xs t i r) (sameTip : Bool) :
    alarm sameTip s xs t = false := by simp [alarm, replay_valid run]

theorem mismatch_halts {s xs t i r bad} (run : PublicRun s xs t i r) (different : bad ≠ t) :
    alarm true s xs bad = true := by
  simp [alarm, replay_valid run, Ne.symm different]

theorem stale_ignored (s xs t) : alarm false s xs t = false := by rfl

theorem invalid_history_halts {s xs t i r m e} (run : PublicRun s xs t i r)
    (bad : ¬Monetary t m e) (cached) :
    alarm true s (xs ++ [(m,e)]) cached = true := by
  simp only [alarm, replay_append, replay_valid run, Option.bind_some]
  simp [(rejected_iff _ _ _).mpr bad]

theorem healthy_verified {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q} {m : Encoding F q} {xs t}
    (hq : 2^254 ≤ q) (run : VerifiedRun m xs t) :
    alarm true genesis (xs.map (fun entry => (entry.1.master,entry.2))) t.pools = false := by
  obtain ⟨_, _, _, _, _, pub, _⟩ := from_rows_to_stock hq run
  exact healthy_no_alarm pub _

end Xad
