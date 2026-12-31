import Calendar
import Equivalence

namespace Independent
open Xad

def issued (x : Body × Nat) := subsidy x.1.height + x.2

def auditEntry (w : Option Window) (x : Flow × Nat) : Option Window :=
  w.bind fun v => checkFlow v x.1 x.2

def events (xs : List (Body × Nat)) := xs.map fun x => (x.1.flow, x.2)

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable {q : Nat} {m : Encoding F q} {s : Book} {w : Window} {xs : List (Body × Nat)}

/-- Make the losses in the independent trace explicit. -/
theorem credit_trace (run : Reduced m xs w s) :
    ∃ ys losses, Path m start ys s losses ∧ ys.map (fun x => (x.body,x.earned)) = xs := by
  induction run with
  | nil => exact ⟨[], 0, .nil, rfl⟩
  | @snoc xs w s b e _ h _ _ ih =>
    obtain ⟨ys, losses, path, eq⟩ := ih
    refine ⟨_, _, .snoc (x := ⟨b,e,scale w b⟩) path h, ?_⟩
    rw [List.map_append, eq]
    rfl

variable [Scalar.Laws F]

theorem public_trace (hq : 2^254 ≤ q) (run : Reduced m xs w s) :
    (events xs).foldl auditEntry (some empty) = some w ∧
    ∃ ms removed, PublicRun genesis ms w.read (total issued xs) removed ∧
      ms.map (fun x => (project x.1,x.2)) = events xs := by
  induction run with
  | nil => exact ⟨rfl, [], 0, .start _, rfl⟩
  | @snoc xs w s b e prev h reg room ih =>
    obtain ⟨sync, sound, _⟩ := reconstruct hq prev
    have ok : Monetary w.read (expand w.read b.flow) e :=
      (derive hq sync sound h reg room).publicCheck
    have check : Audit w.read b.flow e := ((audit_iff _ _ _).mp ok).1
    obtain ⟨read, ms, removed, path, eq⟩ := ih
    have more : events (xs ++ [(b,e)]) = events xs ++ [(b.flow,e)] := List.map_append _ _ _
    rw [more, List.foldl_append, read]
    refine ⟨?_, ms ++ [(expand w.read b.flow,e)],
      removed + b.flow.burn + expiry w.read (expand w.read b.flow) +
        reduction (expand w.read b.flow), ?_, ?_⟩
    · change checkFlow w b.flow e = _
      exact if_pos check
    · have award : issued (b,e) = (expand w.read b.flow).issue := by
        simp only [issued, expand, Master.issue, Body.flow, h.authorized]
      rw [total_append, total_cons, total_nil, Nat.add_zero, award, read_push]
      exact .extend path ok
    · rw [List.map_append, eq]
      rfl

/-- Two accounts of the same branch. The public loss excludes residual
backing still present after flooring. The credit loss includes it. -/
theorem supply (hq : 2^254 ≤ q) (run : Reduced m xs w s) :
    (events xs).foldl auditEntry (some empty) = some w ∧
    s.live ≤ w.read.stock ∧ w.read.stock + miningReserve w.tip ≤ capacity ∧
    ∃ ys losses ms removed,
      Path m start ys s losses ∧ ys.map (fun x => (x.body,x.earned)) = xs ∧
      PublicRun genesis ms w.read (total issued xs) removed ∧
      ms.map (fun x => (project x.1,x.2)) = events xs ∧
      total issued xs = s.live + losses ∧
      total issued xs = w.read.stock + removed ∧
      losses = removed + (w.read.prior - value s.prior.left) := by
  obtain ⟨ys, losses, trace, labels⟩ := credit_trace run
  obtain ⟨audit, ms, removed, pub, flows⟩ := public_trace hq run
  obtain ⟨_, sound, current, _⟩ := reconstruct hq run
  have credits : total issued xs = s.live + losses := by
    rw [← labels, total_map]
    exact from_genesis hq trace
  have accounts : total issued xs = w.read.stock + removed := by
    simpa [genesis, Pools.stock] using (public_history pub).1
  refine ⟨audit, (backed sound).1, sound.valid.2.1, ys, losses, ms, removed,
    trace, labels, pub, flows, credits, accounts, ?_⟩
  have old : value s.prior.left ≤ w.read.prior := sound.priorBound
  unfold Book.live at credits
  unfold Pools.stock at accounts
  omega

/-- After local body pruning, audit any proposed suffix, including an
invalid one. The two starting windows need only agree on their reading. -/
theorem audit_suffix {w v : Window} (agree : w.read = v.read) (suffix : List (Flow × Nat)) :
    (suffix.foldl auditEntry (some w)).map Window.read =
    (suffix.foldl auditEntry (some v)).map Window.read := by
  induction suffix generalizing w v with
  | nil => exact congrArg some agree
  | cons x xs ih =>
    simp only [List.foldl_cons, auditEntry, Option.bind, checkFlow, agree]
    split
    · apply ih
      rw [read_push, read_push, agree]
    · rfl

/-- Keeping a live source record while dropping its spent marker can
invalidate coverage. A recent debit survives the period rotation. -/
theorem keep_retired {s : Book} {c : Coin} (cover : CoveredBook s)
    (issued : c ∈ s.current.issued) (spent : c ∉ s.current.left) (b : Body) (gross : Nat)
    (cut : b.seal) : c.tag ∈ (step s b gross).marks := by
  have marked := (cover.now c issued).resolve_left spent
  simp [step, cut, Book.marks, marked]

end Independent
