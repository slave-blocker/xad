import Disclosure
import Tables

/-! Integer realizations of the public tape and the reference ledger.
No curve element, signature, hash value, or proof transcript is fabricated.
A Frame Unit below stores the integer payment data only. -/
namespace Renewal.Families
open Xad
open OrdinalSerial (Frame materialize)

abbrev Log := List (Notice × Nat)

def frame (h : Nat) (ps : List Payment) (rewards : List Coin) : Frame Unit :=
  ⟨h,ps,rewards,[],0,⟨(),()⟩,0,0⟩

structure FullRow (issued : List Coin) (a : Pick) : Prop where
  length : (slots a).length = 16
  distinct : (slots a).Nodup
  records : a.row ⊆ issued

/-- Check the exact projection of every input row and destination.
This relation describes the three frame shapes used by the witness. -/
inductive Describes (s : State) : List Payment → List Sheet → Prop
  | plain : Describes s [] []
  | ordinary {p : Payment} : p.old = [] → (∀ a ∈ p.current, FullRow s.current.issued a) →
      (∀ c ∈ p.outputs, 0 < c.atoms) →
      Describes s [p] [Renewal.ordinary p]
  | solo {a : Pick} {c : Coin} {x fee : Nat} :
      FullRow s.prior.issued a → 0 < c.atoms → fee ≥ 2 → c.atoms + fee = x →
      Describes s [⟨[a],[],[c],x,fee,0⟩] [.cross [⟨slots a,c.slot,fee,none⟩]]

/-- Pair the public log and the actual ledger of selected integer
credits. For the existence test there are no extra awards. -/
inductive Realized (q : Nat) : Log → List (Block × Nat) → Tape → State → Prop
  | start : Realized q [] [] Renewal.start initial
  | step {log xs v s f ss} :
      Realized q log xs v s → Report q v s f ss → Describes s f.payments ss →
      Audit .strict v (notice (F := Unit) f ss) 0 →
      Realized q (log ++ [(notice f ss,0)]) (xs ++ [(materialize s f,0)])
        (install v (notice f ss)) (advance s (materialize s f))

variable {q : Nat} {s : State} {v : Tape} {log : Log} {xs : List (Block × Nat)}
variable {f : Frame Unit} {ss : List Sheet}

theorem verified (hq : 2^254 ≤ q) (run : Realized q log xs v s) :
    Tracks v s ∧ Prepared v ∧ replay .strict start log = some v ∧ Run q unrestricted initial xs s := by
  induction run with
  | start => exact ⟨genesis_tracks,prepared_start,rfl,.start _⟩
  | @step log xs v s f ss _ h _ ok ih =>
    obtain ⟨track,_,num,run⟩ := ih
    refine ⟨h.install_step hq track ok,prepared_next ok,?_,.extend run (h.accepted track ok) trivial⟩
    rw [pruned num]
    change (check .strict v (notice f ss) 0).bind some = _
    rw [check_ok.mpr ⟨ok,rfl⟩]
    rfl

structure Path (q : Nat) (log : Log) (v : Tape) (s : State) : Prop where
  track : Tracks v s
  ready : Prepared v
  realization : ∃ xs, Realized q log xs v s

theorem origin (q : Nat) : Path q [] start initial :=
  ⟨genesis_tracks,prepared_start,[],.start⟩

theorem Path.extend (path : Path q log v s) (hq : 2^254 ≤ q)
    (h : Report q v s f ss) (desc : Describes s f.payments ss) (ok : Audit .strict v (notice f ss) 0) :
    Path q (log ++ [(notice f ss,0)]) (install v (notice f ss))
      (advance s (materialize s f)) := by
  obtain ⟨xs,prev⟩ := path.realization
  exact ⟨h.install_step hq path.track ok,prepared_next ok,_,.step prev h desc ok⟩

theorem Path.numerical (path : Path q log v s) (hq : 2^254 ≤ q) :
    replay .strict start log = some v := by
  obtain ⟨_,prev⟩ := path.realization
  exact (verified hq prev).2.2.1

theorem Path.matches (path : Path q log v s) (hq : 2^254 ≤ q) :
    ∃ xs, Realized q log xs v s ∧ Matched q xs s ∧ Accurate s (Xad.history xs) := by
  obtain ⟨xs,prev⟩ := path.realization
  have ref := (verified hq prev).2.2.2
  exact ⟨xs,prev,(matching_gate_iff hq).mpr ref,history_accurate hq ref⟩

/-- The ceiling chosen here includes two fee atoms on a miner share. -/
def smallMax := 16502

theorem quiet_report (s : State) (v : Tape) (q h : Nat) (rewards : List Coin) :
    Report q v s (frame h [] rewards) [] := by
  refine ⟨⟨?_,?_,?_,?_,rfl,rfl⟩,List.nodup_nil,?_,Nat.le_refl _,Nat.le_refl _,
    ⟨rfl,rfl,rfl,rfl,Range.point _,.nil⟩,?_⟩
  all_goals simp [frame,Frame.batch,Frame.tags,collect,emptyPayment,Bound,selected,stamps]

theorem quiet_valid (path : Path q log v s) {h : Nat} {rewards : List Coin}
    (order : h = nextHeight v.tip) (paid : value rewards = subsidy h) :
    Audit .strict v (notice (frame h [] rewards) []) 0 := by
  have report := quiet_report s v q h rewards
  have sched : Scheduled v (frame h [] rewards) 0 :=
    ⟨order,rfl,.inl rfl,path.ready.1,paid,rfl⟩
  exact (report.admit_iff path.track sched).mpr
    (stays_allowed .strict path.ready order rfl rfl (report.gross_exact path.track).order)

end Renewal.Families
