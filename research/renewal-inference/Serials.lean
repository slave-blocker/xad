import SoloOnly

/-! Connect the inferred numerical bounds to the ordinal serial itself.
The integer head, completed spans and interpreted values here are ghosts.
The point head is derived by adding the checked target bindings in order. -/
namespace Renewal.Serials
open Xad Xad.Scalar
open OrdinalSerial (Frame Span materialize)

inductive Packed : List Span → Nat → Prop
  | start : Packed [] 0
  | add {xs n w} : Packed xs n → 0 < w → Packed (xs ++ [⟨n,w⟩]) (n+w)

theorem positions {xs n} (pack : Packed xs n) :
    (∀ a ∈ xs, 0 < a.width ∧ a.finish ≤ n) ∧
    xs.Pairwise (fun a b => a.finish ≤ b.start) ∧
    ∀ i, (∃ a ∈ xs, a.has i) ↔ i < n := by
  induction pack with
  | start => simp
  | @add xs n w _ positive ih =>
    refine ⟨?_,List.pairwise_append.mpr ⟨ih.2.1,by simp,?_⟩,?_⟩
    · intro a ha
      rcases List.mem_append.mp ha with prior | last
      · obtain ⟨pos,early⟩ := ih.1 _ prior
        exact ⟨pos,by omega⟩
      · rw [List.mem_singleton.mp last]
        exact ⟨positive,Nat.le_refl _⟩
    · intro a ha b hb
      rw [List.mem_singleton.mp hb]
      exact (ih.1 a ha).2
    · intro i
      constructor
      · rintro ⟨a,ha,hit⟩
        rcases List.mem_append.mp ha with prior | last
        · have := (ih.2.2 i).mp ⟨a,prior,hit⟩; omega
        · rw [List.mem_singleton.mp last] at hit
          exact hit.2
      · intro le
        by_cases first : i < n
        · obtain ⟨a,ha,hit⟩ := (ih.2.2 i).mpr first
          exact ⟨a,List.mem_append.mpr (.inl ha),hit⟩
        · exact ⟨⟨n,w⟩,List.mem_append.mpr (.inr (List.mem_singleton.mpr rfl)),
            Nat.le_of_not_lt first,le⟩

theorem disjoint {xs n} (pack : Packed xs n) :
    xs.Pairwise (fun a b => ∀ i, ¬ (a.has i ∧ b.has i)) := by
  apply List.Pairwise.imp _ (positions pack).2.1
  intro a b le i overlap
  have high := overlap.1.2
  have low := overlap.2.1
  omega

structure Book where
  periodId : Nat
  used : Nat
  spans : List Span

def issue (b : Book) (w : Nat) : Book :=
  if w = 0 then b else ⟨b.periodId,b.used+w,b.spans ++ [⟨b.used,w⟩]⟩

def issueAll (b : Book) (ps : List Payment) :=
  ps.foldl (fun book payment => issue book payment.moved) b

theorem allocation (b : Book) (ps) (pack : Packed b.spans b.used) :
    let a := issueAll b ps
    Packed a.spans a.used ∧ a.used = b.used + (collect ps).moved ∧ a.periodId = b.periodId := by
  induction ps generalizing b with
  | nil => exact ⟨pack,rfl,rfl⟩
  | cons p ps ih =>
    have step : Packed (issue b p.moved).spans (issue b p.moved).used ∧
        (issue b p.moved).used = b.used+p.moved ∧ (issue b p.moved).periodId = b.periodId := by
      unfold issue
      split
      · next zero => exact ⟨pack,by simp [zero],rfl⟩
      · next ne => exact ⟨.add pack (Nat.pos_of_ne_zero ne),rfl,rfl⟩
    obtain ⟨valid,eq,id⟩ := ih (issue b p.moved) step.1
    rw [step.2.1,Nat.add_assoc] at eq
    exact ⟨valid,eq,id.trans step.2.2⟩

def post (b : Book) (entry : Block × Nat) :=
  if entry.1.master.seal then Book.mk (b.periodId+1) 0 [] else issueAll b entry.1.payments

def book (xs : List (Block × Nat)) := xs.foldl post ⟨0,0,[]⟩

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {log p xs v s removed}

def cursor (m : Encoding F q) (b : Book) (s : State) (endPoint : Coordinates F) :=
  Packed b.spans b.used ∧ b.used + s.pools.prior ≤ capacity ∧
    Represents m.direction endPoint (m.ofNat b.used)

/-- The last event is charged before expiry, even though its masked
endpoint is then discarded. The frame bounds are inferred by the scanner. -/
theorem append {b : Book} {endPoint} {f : Frame F} {ss} {v : Tape} {s : State}
    (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss)
    (start : cursor m b s endPoint) :
    let a := issueAll b f.payments
    Packed a.spans a.used ∧ a.used ≤ capacity ∧
    (incoming v.prior.table ss).Has (a.used - b.used) ∧
    Represents m.direction (endPoint.plus f.delta) (m.ofNat a.used) := by
  obtain ⟨valid,eq,_⟩ := allocation b f.payments start.1
  have money := (recorded hq tr h).gross
  have charged := (debits_paid hq tr h).gross
  have reserve := start.2.1
  have price := (OrdinalSerial.scan_facts hq h.rows.scan).1.priced
  change (issueAll b f.payments).used = b.used + f.batch.moved at eq
  dsimp only
  refine ⟨valid,by omega,?_,?_⟩
  · rw [eq,Nat.add_sub_cancel_left]; exact money
  · rw [eq]; exact OrdinalSerial.extend_end start.2.2 price

/-- For every branch there is a book whose spans refer exactly to its
payment sequence since the last seal. Wrapping heights do not reuse IDs. -/
theorem serial_history (hq : 2^254 ≤ q) (run : Branch m p log xs v s removed) :
    ∃ endPoint, cursor m (book xs) s endPoint := by
  induction run with
  | genesis =>
    exact ⟨OrdinalSerial.zeroEnd m,.start,Nat.zero_le _,OrdinalSerial.zero_rep m⟩
  | @extend log xs v s removed f ss e path h _ ih =>
    obtain ⟨point,prev⟩ := ih
    have tr := (history hq path).invariant
    obtain ⟨valid,_,_,rep⟩ := append hq tr h prev
    have bookEq : book (xs ++ [(materialize s f,e)]) = post (book xs) (materialize s f,e) := by
      rw [book,List.foldl_append]; rfl
    rw [bookEq]
    by_cases cut : (materialize s f).master.seal
    · simp only [post,if_pos cut]
      refine ⟨OrdinalSerial.zeroEnd m,.start,?_,OrdinalSerial.zero_rep m⟩
      rw [advance_pools,finish,if_pos cut,Nat.zero_add]
      exact Nat.le_trans (Nat.min_le_right _ _) (Nat.sub_le _ _)
    · simp only [post,if_neg cut]
      refine ⟨point.plus f.delta,valid,?_,rep⟩
      rw [advance_pools,finish,if_neg cut]
      have eq := (allocation (book xs) f.payments prev.1).2.1
      have deb := (debits_paid hq tr h).gross
      have cap := prev.2.1
      change (issueAll (book xs) f.payments).used + (s.pools.prior - f.batch.moved) ≤ capacity
      change (issueAll (book xs) f.payments).used = (book xs).used + f.batch.moved at eq
      omega

end Renewal.Serials
