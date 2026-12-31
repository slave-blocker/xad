import Refinement

/-! Follow both a public execution and the corresponding reference blocks.
Neither spent assignments nor reference balances enter the public checker. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame materialize)

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {v : Tape} {s : State} {p : Policy}
variable {log : List (Notice × Nat)} {xs : List (Block × Nat)} {removed : Nat}

def issued (log : List (Notice × Nat)) := total (fun a => a.1.issuance) log

inductive Branch (m : Encoding F q) (p : Policy) :
    List (Notice × Nat) → List (Block × Nat) → Tape → State → Nat → Prop
  | genesis : Branch m p [] [] start initial 0
  | extend {log xs v s removed f ss e} :
      Branch m p log xs v s removed →
      Checked m s f ss →
      Audit p v (notice f ss) e →
      Branch m p (log ++ [(notice f ss,e)]) (xs ++ [(materialize s f,e)])
        (install v (notice f ss)) (advance s (materialize s f))
        (removed + f.batch.burn + expiry s.pools (materialize s f).master +
          reduction (materialize s f).master)

structure Result (q : Nat) (p : Policy) (log : List (Notice × Nat)) (xs : List (Block × Nat))
    (v : Tape) (s : State) (removed : Nat) : Prop where
  invariant : Tracks v s
  numerical : replay p start log = some v
  reference : Run q unrestricted initial xs s
  room : v.stock.hi + miningReserve v.tip ≤ capacity
  identity : issued log = s.pools.stock + removed

theorem history (hq : 2^254 ≤ q) (run : Branch m p log xs v s removed) :
    Result q p log xs v s removed := by
  induction run with
  | genesis =>
    exact ⟨genesis_tracks,rfl,.start _,by decide,rfl⟩
  | @extend log xs v s removed f ss e _ checked ok ih =>
    have acc := accepted hq ih.invariant checked ok
    refine ⟨install_step hq ih.invariant checked ok,?_,.extend ih.reference acc trivial,?_,?_⟩
    · have step := check_ok.mpr ⟨ok,rfl⟩
      rw [replay_append,ih.numerical]
      change (check p v (notice f ss) e).bind some = _
      rw [step]
      rfl
    · rw [installed_tip]
      exact ok.2.2.2.2.2.2.2.2.2.2
    · have step := stock_identity acc.publicCheck
      have prior := ih.identity
      change s.pools.stock + (notice f ss).issuance = _ + f.batch.burn + _ + _ at step
      rw [advance_pools]
      unfold issued at prior ⊢
      rw [total_append,total_cons,total_nil,Nat.add_zero]
      dsimp only
      omega

/-- All quantitative bounds refer to the issued schedule and the public
tape. The removed index counts actual losses, including rounding reserves
only when the corresponding backing really expires or is reduced. -/
theorem conservation (hq : 2^254 ≤ q) (run : Branch m p log xs v s removed) :
    replay p start log = some v ∧
    s.outstanding ≤ s.pools.stock ∧ s.pools.stock ≤ v.stock.hi ∧
    v.stock.hi + miningReserve v.tip ≤ capacity ∧
    issued log = s.pools.stock + removed ∧
    ((Range.exact (issued log)).sub v.stock).Has removed ∧
    Matched q xs s ∧ Accurate s (Xad.history xs) := by
  have res := history hq run
  have stock := res.invariant.stock
  have loss := (Range.point (issued log)).sub stock
  rw [show issued log - s.pools.stock = removed by have := res.identity; omega] at loss
  exact ⟨res.numerical,(backed res.invariant.sound).1,stock.2,res.room,res.identity,
    loss,(matching_gate_iff hq).mpr res.reference,history_accurate hq res.reference⟩

/-- Different private histories with identical public numerical data
lead to identical decisions on every common public continuation. -/
theorem no_extra_numeric_observation {ys w t lost} (hq : 2^254 ≤ q)
    (a : Branch m p log xs v s removed) (b : Branch m p log ys w t lost) :
    v = w ∧ ∀ suffix, replay p v suffix = replay p w suffix := by
  have eq := Option.some.inj ((history hq a).numerical.symm.trans (history hq b).numerical)
  exact ⟨eq,fun _ => by rw [eq]⟩

theorem strict_to_receipts {v b e} (a : Audit .strict v b e) : Audit .receipts v b e := by
  obtain ⟨height,eligible,valid,room,miner,prover,old,now,ordered,test,reserve⟩ := a
  refine ⟨height,eligible,valid,room,miner,prover,old,now,ordered,?_,reserve⟩
  rcases (strict_iff _ _ _ _).mp test with exact | fits
  · exact .inl exact
  · exact .inr (.inl fits)

omit [Laws F] in
theorem upgrade (run : Branch m .strict log xs v s removed) :
    Branch m .receipts log xs v s removed := by
  induction run with
  | genesis => exact .genesis
  | extend _ proof audit ih => exact .extend ih proof (strict_to_receipts audit)

theorem outside_impossible (hq : 2^254 ≤ q)
    (run : Branch m p log xs v s removed) {reported : Nat} (outside : ¬ v.stock.Has reported) :
    reported ≠ s.pools.stock := by
  intro eq
  rw [eq] at outside
  exact outside (history hq run).invariant.stock

end Renewal
