import Exposure.History

/-! Lift the concrete integer histories into the augmented scanner.
Only the payment data already fixed by the history are used. -/
namespace Renewal.Exposure
open Xad Families Availability
open OrdinalSerial (Frame materialize)

variable {q p e : Nat} {s : State} {v : Tape} {z : Scan}
variable {f : Frame Unit} {ss : List Sheet} {ps : List Payment}
variable {policy : Policy} {log : Families.Log} {xs : List (Block × Nat)}

theorem described (tr : Tracks v s) (h : Describes s ps ss)
    (b : Balanced s.prior.issued s.current.issued (collect ps)) :
    Reads v.prior.table (members ss) (selected (collect ps).old) := by
  cases h with
  | plain => exact .nil
  | ordinary clear _ _ => rw [one,clear]; exact .nil
  | @solo a c x fee _ positive _ net =>
    rw [one] at b ⊢
    have link : a.bound := b.linksOld _ (List.mem_singleton_self _)
    have mem : a.source ∈ s.prior.issued := b.lookupOld (List.mem_singleton_self _)
    have value : a.source.atoms = x := b.migration
    have inside : a.source.slot ∈ slots a := List.mem_map.mpr ⟨_,link.1,rfl⟩
    have bound := row_mem inside (tr.old.align.lookup mem)
    exact .cons inside ⟨Nat.max_le.mpr ⟨bound.1,by dsimp only; omega⟩,bound.2⟩ .nil

theorem separate_reads (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Separate s ps ss)
    (ok : ∀ a ∈ ps, Local q s.prior.issued s.current.issued a) :
    Reads v.prior.table (members ss) (selected (collect ps).old) := by
  induction h with
  | nil => exact .nil
  | @cons a b xs ys oneView _ _ ih =>
    have oneBal := local_balance hq (ok a (by simp))
    have single := described tr oneView (by rw [one]; exact oneBal)
    rw [one] at single
    have rest := ih (fun x hx => ok _ (by simp [hx]))
    rw [show members (b::ys) = members [b] ++ members ys by cases b <;> simp [members]]
    simp only [collect,join,selected,List.map_append]
    exact single.append rest

theorem read_many (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Report q v s f ss)
    (desc : Separate s f.payments ss) :
    Reads v.prior.table (members ss) (selected f.batch.old) := by
  have cap := tr.sound.valid.2.1
  unfold Pools.stock at cap
  have cash := (h.debits_paid tr).gross
  exact separate_reads hq tr desc (h.payments (by omega))

def Reached (p : Nat) (policy : Policy) (log : Families.Log) (v : Tape) (s : State) :=
  ∃ z, replay policy p (resume start) log = some z ∧ z.tape = v ∧ Valid p z s

theorem Reached.extend (hq : 2^254 ≤ q) (a : Reached p policy log v s)
    (h : Report q v s f ss) (pass : Audit .strict v (notice f ss) e)
    (r : Reads v.prior.table (members ss) (selected f.batch.old)) :
    Reached p policy (log ++ [(notice f ss,e)]) (install v (notice f ss))
      (advance s (materialize s f)) := by
  obtain ⟨z,run,eq,tr⟩ := a
  subst v
  have gate : Audit policy z.tape (notice f ss) e := by
    cases policy with
    | strict => exact pass
    | receipts => exact strict_to_receipts pass
  obtain ⟨ok,same⟩ := keep (p := p) gate
  refine ⟨_,?_,same,(step hq tr (f := f) (ss := ss) ⟨h,r⟩ ok).2⟩
  rw [pruned run,replay,check,if_pos ok]
  rfl

theorem realized (hq : 2^254 ≤ q) (a : Realized q log xs v s) (p policy) :
    Reached p policy log v s := by
  induction a with
  | start => exact ⟨_,rfl,rfl,start_valid genesis_tracks _⟩
  | step prev h desc ok ih =>
    exact ih.extend hq h ok (described (verified hq prev).1 desc h.balanced)

theorem reachable (hq : 2^254 ≤ q) (a : Prefix q log xs v s) (p policy) :
    Reached p policy log v s := by
  induction a with
  | first path => exact realized hq path p policy
  | add prev h desc _ ok ih => exact ih.extend hq h ok (read_many hq (checked hq prev).1 h desc)

end Renewal.Exposure
