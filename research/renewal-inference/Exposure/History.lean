import Exposure.Sound
import Serials

/-! Composition from genesis. The bookkeeping consists of the ordinary
debit serial, the private ordinal span and one derived flag per prior
position. Only the first two use payment evidence. -/
namespace Renewal.Exposure
open Xad Xad.Scalar
open OrdinalSerial (Frame materialize)
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q p e : Nat} {m : Encoding F q} {log : Families.Log} {policy : Policy}
variable {xs : List (Block × Nat)} {z : Scan} {s : State} {removed : Nat}

/-- Branches are indexed by the exact reference payments. The
numerical check on its own cannot establish that a payment exists. -/
inductive Branch (m : Encoding F q) (policy : Policy) (p : Nat) :
    Families.Log → List (Block × Nat) → Scan → State → Nat → Prop
  | genesis : Branch m policy p [] [] (resume start) initial 0
  | extend {log xs z s removed f ss e} :
      Branch m policy p log xs z s removed →
      Checked m s f ss →
      Approved policy p z (notice f ss) e →
      Branch m policy p (log ++ [(notice f ss,e)]) (xs ++ [(materialize s f,e)])
        (next policy p z (notice f ss)) (advance s (materialize s f))
        (removed + f.batch.burn + expiry s.pools (materialize s f).master +
          reduction (materialize s f).master)

structure Result (q : Nat) (policy : Policy) (p : Nat) (log : Families.Log)
    (xs : List (Block × Nat)) (z : Scan) (s : State) (removed : Nat) : Prop where
  valid : Valid p z s
  numerical : replay policy p (resume start) log = some z
  reference : Run q unrestricted initial xs s
  room : z.tape.stock.hi + miningReserve z.tape.tip ≤ capacity
  identity : issued log = s.pools.stock + removed

theorem history (hq : 2^254 ≤ q) (run : Branch m policy p log xs z s removed) :
    Result q policy p log xs z s removed := by
  induction run with
  | genesis => exact ⟨start_valid genesis_tracks _,rfl,.start _,by decide,rfl⟩
  | @extend log xs z s removed f ss e _ checked ok ih =>
    obtain ⟨acc,sound⟩ := step hq ih.valid (evidence hq ih.valid checked) ok
    refine ⟨sound,?_,.extend ih.reference acc trivial,?_,?_⟩
    · rw [pruned ih.numerical,replay,check,if_pos ok]; rfl
    · simp only [next,tip]
      exact ok.2.2.2.2.2.2.2.2.2.2
    · have eq := stock_identity acc.publicCheck
      have prior := ih.identity
      change s.pools.stock + (notice f ss).issuance = _ + f.batch.burn + _ + _ at eq
      rw [advance_pools]
      unfold issued at prior ⊢
      rw [total_append,total_cons,total_nil,Nat.add_zero]
      dsimp only
      omega

/- Keeping a path that passed the earlier rule needs no new payment
evidence. The new flags depend only on the numerical notices. -/
omit [Laws F] in
theorem preserve {v : Tape} (p : Nat) (run : Renewal.Branch m policy log xs v s removed) :
    ∃ z, Branch m policy p log xs z s removed ∧ z.tape = v := by
  induction run with
  | genesis => exact ⟨_,.genesis,rfl⟩
  | @extend log xs v s removed f ss e _ h ok ih =>
    obtain ⟨z,run,eq⟩ := ih
    subst v
    obtain ⟨pass,same⟩ := keep (p := p) ok
    exact ⟨_,.extend run h pass,same⟩

theorem serials (hq : 2^254 ≤ q) (run : Branch m policy p log xs z s removed) :
    ∃ endPoint, Serials.cursor m (Serials.book xs) s endPoint := by
  induction run with
  | genesis => exact ⟨OrdinalSerial.zeroEnd m,.start,Nat.zero_le _,OrdinalSerial.zero_rep m⟩
  | @extend log xs z s removed f ss e path h _ ih =>
    obtain ⟨point,prev⟩ := ih
    have tr := (history hq path).valid.track
    obtain ⟨valid,_,_,rep⟩ := Serials.append hq tr h prev
    simp only [Serials.book,List.foldl_append,List.foldl_cons,List.foldl_nil,Serials.post]
    by_cases cut : (materialize s f).master.seal
    · rw [if_pos cut]
      refine ⟨OrdinalSerial.zeroEnd m,.start,?_,OrdinalSerial.zero_rep m⟩
      rw [advance_pools,finish,if_pos cut,Nat.zero_add]
      exact Nat.le_trans (Nat.min_le_right _ _) (Nat.sub_le _ _)
    · rw [if_neg cut]
      refine ⟨point.plus f.delta,valid,?_,rep⟩
      rw [advance_pools,finish,if_neg cut]
      have eq := (Serials.allocation (Serials.book xs) f.payments prev.1).2.1
      have deb := (debits_paid hq tr h).gross
      have cap := prev.2.1
      change (Serials.issueAll (Serials.book xs) f.payments).used +
          (s.pools.prior - f.batch.moved) ≤ capacity
      change (Serials.issueAll (Serials.book xs) f.payments).used =
          (Serials.book xs).used + f.batch.moved at eq
      omega

theorem conservation (hq : 2^254 ≤ q) (run : Branch m policy p log xs z s removed) :
    replay policy p (resume start) log = some z ∧
    s.outstanding ≤ s.pools.stock ∧ s.pools.stock ≤ z.tape.stock.hi ∧
    z.tape.stock.hi + miningReserve z.tape.tip ≤ capacity ∧
    issued log = s.pools.stock + removed ∧
    ((Range.exact (issued log)).sub z.tape.stock).Has removed ∧
    Matched q xs s ∧ Accurate s (Xad.history xs) ∧
    ∃ endPoint, Serials.cursor m (Serials.book xs) s endPoint := by
  have res := history hq run
  have stock := res.valid.track.stock
  have loss := (Range.point (issued log)).sub stock
  rw [show issued log - s.pools.stock = removed by have := res.identity; omega] at loss
  exact ⟨res.numerical,(backed res.valid.track.sound).1,stock.2,res.room,res.identity,
    loss,(matching_gate_iff hq).mpr res.reference,history_accurate hq res.reference,serials hq run⟩

theorem same_observation {ys w t lost} (hq : 2^254 ≤ q)
    (a : Branch m policy p log xs z s removed) (b : Branch m policy p log ys w t lost) :
    z = w ∧ ∀ suffix, replay policy p z suffix = replay policy p w suffix := by
  have eq := Option.some.inj ((history hq a).numerical.symm.trans (history hq b).numerical)
  exact ⟨eq,fun _ => by rw [eq]⟩

end Renewal.Exposure
