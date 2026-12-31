import History

/-! No admission regression compared with a full-width public envelope
on a renewal frame and [0,0] on frames without old debits. The older
reference rule is allowed to perform a separate certificate check. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame View Admit materialize newLow newHigh update)

structure Refines {F : Type} (v : Tape) (u : View F) : Prop where
  tip : v.tip = u.tip
  stock : v.stock.Within ⟨u.stockLo,u.stockHi⟩
  current : v.current.Within ⟨u.nowLo,u.nowHi⟩

def Wide {F : Type} (f : Frame F) :=
  f.lo = 0 ∧ (capacity ≤ f.hi ∨ f.batch.old = [])

theorem no_imports {sheets : List Sheet} (t : Table) (no : total Sheet.old sheets = 0) :
    incoming t sheets = .exact 0 := by
  induction sheets with
  | nil => rfl
  | cons s ss ih =>
    rw [total_cons] at no
    have no : s.old = 0 ∧ total Sheet.old ss = 0 := by omega
    rw [incoming,ih no.2]
    cases s with
    | standard => rfl
    | cross ps =>
      have empty := List.length_eq_zero.mp (show ps.length = 0 from no.1)
      subst ps
      rfl

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {v : Tape} {u : View F} {s : State} {f : Frame F}
variable {ss : List Sheet} {e : Nat}

omit [Laws F] [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] in
theorem Report.count_ok (tr : Tracks v s) (h : Report q v s f ss) :
    total Sheet.old ss ≤ v.prior.left ∧ total Sheet.now ss ≤ v.now.left := by
  have deb := h.debits_paid tr
  have facts := h.seen
  have o := debit_size deb.old deb.oldOnce
  have n := debit_size deb.now deb.nowOnce
  simp only [selected,List.length_map] at o n
  rw [facts.old,facts.current,tr.old.count,tr.now.count]
  omega

omit [Laws F] [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] in
theorem narrower (rel : Refines v u) (wide : Wide f) (room : u.stockHi ≤ capacity)
    (facts : Summary v.prior.table v.now.table f.batch ss) :
    (gross v (notice f ss)).Within ⟨newLow u f,newHigh u f⟩ := by
  have stock : v.stock.hi ≤ u.stockHi := rel.stock.2
  have low : u.nowLo ≤ v.current.lo := rel.current.1
  have high : v.current.hi ≤ u.nowHi := rel.current.2
  have zero := wide.1
  have bound : capacity ≤ f.hi ∨ incoming v.prior.table ss = .exact 0 := by
    rcases wide.2 with large | nil
    · exact .inl large
    · exact .inr (no_imports _ (by rw [facts.old,nil]; rfl))
  simp only [gross,byRows,Range.meet,Range.Within,Range.flow,Range.add,Range.sub,
    stockBeforeCut,notice,Notice.burn,Notice.issuance,facts.burn,newLow,newHigh,Frame.issue]
  rcases bound with large | empty
  · omega
  · rw [empty]; simp only [Range.exact]; omega

omit [Laws F] in
theorem extension (rel : Refines v u) (facts : Summary v.prior.table v.now.table f.batch ss)
    (bounds : (gross v (notice f ss)).Within ⟨newLow u f,newHigh u f⟩) :
    Refines (install v (notice f ss)) (update m u f) := by
  have lo : newLow u f ≤ (gross v (notice f ss)).lo := bounds.1
  have hi : (gross v (notice f ss)).hi ≤ newHigh u f := bounds.2
  have low : u.stockLo ≤ v.stock.lo := rel.stock.1
  have high : v.stock.hi ≤ u.stockHi := rel.stock.2
  by_cases cut : f.seal
  · have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [install,update,if_pos yes,if_pos cut]
    exact ⟨rfl,by simp only [Range.Within,Range.clip]; omega,
      ⟨Nat.le_refl _,Nat.le_refl _⟩⟩
  · have no : (notice f ss).seal ≠ true := fun h => cut (of_decide_eq_true h)
    simp only [install,update,if_neg no,if_neg cut]
    refine ⟨rfl,?_,bounds⟩
    simp only [stockBeforeCut,Range.Within,Range.flow,notice,Notice.issuance,Notice.burn,
      facts.burn,Frame.issue]
    omega

theorem preserved_step (hq : 2^254 ≤ q) (tr : Tracks v s) (rel : Refines v u)
    (wide : Wide f) (ok : Admit m u s f e) (h : Checked m s f ss) :
    Audit .strict v (notice f ss) e ∧
    Refines (install v (notice f ss)) (update m u f) := by
  have facts := recorded hq tr h
  have room := ok.room
  have bounds := narrower rel wide (by omega) facts
  have ref := extension (m := m) rel facts bounds
  have ordered := (gross_exact hq tr h).order
  obtain ⟨prev,now⟩ := (report hq tr h).count_ok tr
  refine ⟨⟨?_,ok.earned,ok.allowed,?_,?_,?_,prev,now,ordered,?_,?_⟩,ref⟩
  · rw [rel.tip]; exact ok.height
  · rw [rel.tip]
    exact Nat.le_trans (Nat.add_le_add_right (Nat.add_le_add_right rel.stock.2 _) _) room
  · simp only [notice,Notice.burn,Notice.fees,reward_sum,facts.burn,facts.fee]; exact ok.miner
  · simp only [notice,reward_sum]; exact ok.prover
  · apply (strict_iff _ _ _ _).mpr
    change _ ∨ _ + OrdinalSerial.due f.height ≤ retainedLimit
    have guard := ok.guard
    simp only [Range.Within] at bounds
    omega
  · exact Nat.le_trans (Nat.add_le_add_right ref.stock.2 _) ok.reserve

/-- Only the former rule's arithmetic and interpreted evidence matter.
Keep the identical sequence of payments and entitlements in the indices. -/
inductive Broad (m : Encoding F q) : List (Block × Nat) → View F → State → Nat → Prop
  | genesis : Broad m [] (OrdinalSerial.start m) initial 0
  | extend {xs u s removed f e} :
      Broad m xs u s removed → Wide f → Admit m u s f e →
      Broad m (xs ++ [(materialize s f,e)]) (update m u f)
        (advance s (materialize s f))
        (removed + f.batch.burn + expiry s.pools (materialize s f).master +
          reduction (materialize s f).master)

theorem dominates {xs removed} (hq : 2^254 ≤ q) (run : Broad m xs u s removed) :
    ∃ log v, Branch m .strict log xs v s removed ∧ Refines v u ∧
      ∀ pair ∈ log, pair.1.sheets.all Sheet.unquoted = true := by
  induction run with
  | genesis =>
    exact ⟨[],start,.genesis,⟨rfl,⟨Nat.le_refl _,Nat.le_refl _⟩,
      ⟨Nat.le_refl _,Nat.le_refl _⟩⟩,by simp⟩
  | @extend xs u s removed f e _ wide ok ih =>
    obtain ⟨log,v,path,rel,prior⟩ := ih
    obtain ⟨ss,rows,basic⟩ := no_extra_data ok.scan
    have h : Checked m s f ss := ⟨rows,ok.distinct,ok.fresh⟩
    obtain ⟨aud,ref⟩ := preserved_step hq (history hq path).invariant rel wide ok h
    refine ⟨_,_,.extend path h aud,ref,?_⟩
    intro pair mem
    rcases List.mem_append.mp mem with old | last
    · exact prior _ old
    · rw [List.mem_singleton.mp last]; exact basic

end Renewal
