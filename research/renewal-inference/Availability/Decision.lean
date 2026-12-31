import Availability.Calendar

/-! Separate a privately funded payment from the public interval
test. The exact numerical reference accepts each world separately. -/
namespace Renewal.Availability
open Xad Families
open OrdinalSerial (Frame materialize due)

/-- Prioritise the exact ledger for a comparison only. Its post-step
reserve follows from the same public bound even without a cut decision. -/
theorem reference {F : Type} {q : Nat} {s : State} {v : Tape} {f : Frame F} {ss e}
    (tr : Tracks v s) (h : Report q v s f ss) (schedule : Scheduled v f e) :
    Accepted q s (materialize s f) e := by
  have post := post_room (b := notice f ss) (v := v) schedule.height schedule.room
  obtain ⟨order,earn,allowance,room,mine,award⟩ := schedule
  have deb := h.debits_paid tr
  have upper := (h.before_after tr).1.2
  rw [tr.tip] at room order
  have fit := Nat.le_trans (Nat.add_le_add_right
    (Nat.add_le_add_right tr.stock.2 _) _) room
  have cap := tr.sound.valid.2.1
  unfold Pools.stock at cap
  have old := deb.gross
  have costs := deb.covered
  refine ⟨⟨order,earn,allowance,fit,rfl,deb.gross,deb.covered,deb.costs,deb.funded,?_,
    Nat.le_trans (Nat.add_le_add_right upper _) post⟩,
    h.payments (show f.batch.moved ≤ capacity by omega),
    h.distinct,h.fresh,rfl,rfl,rfl,?_⟩
  · change s.pools.current + f.batch.moved + f.issue - f.batch.burn + f.batch.burn =
      s.pools.current + f.batch.moved + f.issue
    omega
  · change value (f.miners ++ f.provers) + f.batch.burn = f.issue + f.batch.fee
    unfold value at *
    rw [total_append,Frame.issue]
    omega

def candidate (day : Nat) := master 3637 (day+1) count 1
def publicView (day : Nat) := visible (day+1) count 1
def proposal (s : State) (day : Nat) := materialize s (candidate day)

theorem identical_payment (x day : Nat) : master x (day+1) count 1 = candidate day := by
  simp only [candidate,master,List.range'_succ,List.range'_zero,List.map_cons,List.map_nil]
  rfl

theorem fixed_value (day : Nat) :
    (candidate day).batch.moved = 16500 ∧ (candidate day).batch.fee = 2 ∧
    (candidate day).batch.burn = 0 ∧ (candidate day).batch.credit = 16498 := by
  exact ⟨rfl,rfl,rfl,rfl⟩

variable {q x day : Nat} {s : State} {v : Tape} {log : Families.Log}

structure Funded (q : Nat) (day : Nat) (log : Families.Log) (v : Tape) (s : State) : Prop where
  proof : Report q v s (candidate day) (sheets count 1)
  shape : Separate s (candidate day).payments (sheets count 1)
  time : Scheduled v (candidate day) 0
  checks : Accepted q s (proposal s day) 0
  matching : ∃ xs, Prefix q log xs v s ∧
    Matched q (xs ++ [(proposal s day,0)]) (advance s (proposal s day))
  live : shareAt (key count) ∈ s.prior.left ∧ (shareAt (key count)).tag ∉ s.marks

theorem funded (hq : 2^254 ≤ q) (a : Stage q x day count log v s) (lt : day < period) :
    Funded q day log v s := by
  obtain ⟨r,sep,_⟩ := reports hq a.state (Nat.le_refl (count+1)) (day+1)
  have pay := scheduled a lt (k := 1) (by decide)
  rw [identical_payment] at r sep pay
  have ok := reference a.state.track r pay
  obtain ⟨xs,pre⟩ := a.valid
  have run := (checked hq pre).2.2.2
  have issued : shareAt (key count) ∈ s.prior.issued :=
    a.state.available.shares _ (by decide) (key_bound (Nat.le_refl _))
  have fresh : (shareAt (key count)).tag ∉ s.marks := by
    change Tag.serial (0*10000000 + key count) ∉ s.marks
    rw [Nat.zero_mul,Nat.zero_add]
    exact a.state.fresh count (Nat.le_refl _)
  exact ⟨r,sep,pay,ok,⟨_,pre,(matching_gate_iff hq).mpr (.extend run ok trivial)⟩,
    (a.state.track.sound.priorCover _ issued).resolve_right fresh,fresh⟩

theorem value_due (a : Stage q x day count log v s) (lt : day < period) :
    (proposal s day).master.created + due (period+(day+1)) =
      91238400000 + paid x count + 16500 := by
  have total := (early lt).2.2
  obtain ⟨moved,_,burn,_⟩ := fixed_value day
  have issue : (candidate day).issue = 264000 := (early lt).2.1
  change s.pools.current + (candidate day).batch.moved + (candidate day).issue -
    (candidate day).batch.burn + _ = _
  rw [a.total,moved,burn,issue]
  omega

/-- An arbitrary notice with exactly one old debit, no extra award
or burn, and an incoming interval covering the known 16,500 atoms.
This includes any truthful cap and different choices of decoys. -/
structure Covers (day : Nat) (v : Tape) (b : Notice) : Prop where
  atHeight : b.height = period+(day+1)
  one : total Sheet.old b.sheets = 1
  amount : (incoming v.prior.table b.sheets).Has 16500
  zero : b.burn = 0
  reward : b.extra = 0

theorem original (h : Funded q day log v s) : Covers day v (publicView day) :=
  ⟨rfl,rfl,h.proof.seen.gross,rfl,rfl⟩

/-- Strengthen the forward test by giving the evaluator the target's
exact gross amount. Both histories still fit. -/
def givenAmount (v : Tape) (b : Notice) : Range :=
  ((v.current.add (.exact 16500)).flow b.issuance b.burn).meet
    ((stockBeforeCut v b).sub (remaining v b))

theorem survives {b : Notice} (a : Stage q x day count log v s) (h : Funded q day log v s)
    (test : Covers day v b) :
    (gross v b).Has (proposal s day).master.created ∧
    (givenAmount v b).Has (proposal s day).master.created := by
  have certified := h.proof.gross_exact a.state.track
  change (gross v (publicView day)).Has (proposal s day).master.created at certified
  have same : b.issuance = (publicView day).issuance := by
    rw [Notice.issuance,test.atHeight,test.reward]; rfl
  have rest : remaining v b = remaining v (publicView day) := by
    rw [remaining,oldAfter,test.one]; rfl
  have stock : stockBeforeCut v b = stockBeforeCut v (publicView day) := by
    rw [stockBeforeCut,same,test.zero]; rfl
  have earlier : ((stockBeforeCut v b).sub (remaining v b)).Has
      (proposal s day).master.created := by
    rw [rest,stock]
    exact ⟨Nat.le_trans (Nat.le_max_right _ _) certified.1,
      Nat.le_trans certified.2 (Nat.min_le_right _ _)⟩
  have exact : ∀ u : Range, u.Has 16500 →
      ((v.current.add u).flow b.issuance b.burn).Has (proposal s day).master.created := by
    intro u mem
    rw [same,test.zero]
    have eq := (fixed_value day).1
    have zero := (fixed_value day).2.2.1
    change Range.Has _ (s.pools.current + (candidate day).batch.moved +
      (candidate day).issue - (candidate day).batch.burn)
    rw [eq,zero]
    exact (a.state.track.current.add mem).flow _ _
  exact ⟨(exact _ test.amount).meet earlier,(exact _ (Range.point _)).meet earlier⟩

end Renewal.Availability
