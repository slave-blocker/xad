import Scanner

/-! Interpretation of public notices. A tape contains records for every
issued slot, including spent decoys. Its left count and intervals are
derived. No list of real selections is supplied to the public replay. -/
namespace Renewal
open Xad Xad.Scalar
open OrdinalSerial (Frame materialize scan_facts)

def rewardView (c : Coin) : Award := ⟨c.slot,c.atoms⟩

def notice {F : Type} (f : Frame F) (sheets : List Sheet) : Notice :=
  ⟨f.height,sheets,f.miners.map rewardView,f.provers.map rewardView,f.award⟩

theorem reward_sum (cs : List Coin) : total Award.atoms (cs.map rewardView) = value cs :=
  total_map _ _ _

theorem award_records (cs : List Coin) :
    (cs.map rewardView).map Award.record = cs.map reward := by
  rw [List.map_map]; rfl

structure Indexed (c : Catalog) (a : Inventory) : Prop where
  align : Aligned c.table a.issued
  sub : a.left.Sublist a.issued
  count : c.left = a.left.length

theorem empty_index : Indexed vacant emptyStock :=
  ⟨.nil,.slnil,rfl⟩

structure Tracks (v : Tape) (s : State) : Prop where
  sound : Sound s
  tip : v.tip = s.pools.tip
  stock : v.stock.Has s.pools.stock
  current : v.current.Has s.pools.current
  old : Indexed v.prior s.prior
  now : Indexed v.now s.current
  dust : v.dust.Has (s.pools.prior - value s.prior.left)
  exactCurrent : value s.current.left = s.pools.current

theorem genesis_tracks : Tracks start initial :=
  ⟨initial_sound,rfl,Range.point _,Range.point _,empty_index,empty_index,Range.point _,rfl⟩

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {v : Tape} {s : State} {f : Frame F}
variable {ss : List Sheet} {p : Policy} {e : Nat}

/-- Monetary input checks before the public budget test. Frame.lo and
Frame.hi are ignored throughout. In particular no certificate for the
aggregate migration is needed. -/
structure Checked (m : Encoding F q) (s : State) (f : Frame F) (ss : List Sheet) : Prop where
  rows : ShowAll m s.prior.issued s.current.issued f.payments f.delta ss
  distinct : f.tags.Nodup
  fresh : ∀ t ∈ f.tags, t ∉ s.marks

structure Debits (s : State) (pay : Payment) : Prop where
  old : selected pay.old ⊆ s.prior.left
  now : selected pay.current ⊆ s.current.left
  oldOnce : (selected pay.old).Nodup
  nowOnce : (selected pay.current).Nodup
  gross : pay.moved ≤ s.pools.prior
  covered : pay.burn ≤ s.pools.current
  costs : pay.burn ≤ pay.fee
  funded : pay.fee ≤ s.pools.current + pay.moved
  charged : value (debit s.prior.left (selected pay.old)) + pay.moved = value s.prior.left

/-- The accounting interface after interpreting selectors and digit equations.
Exposing this layer also permits constructive integer histories without
assuming that anyone has produced a signed proof transcript. -/
structure Report (q : Nat) (v : Tape) (s : State) (f : Frame F) (ss : List Sheet) : Prop where
  balanced : Balanced s.prior.issued s.current.issued f.batch
  distinct : f.tags.Nodup
  fresh : ∀ t ∈ f.tags, t ∉ s.marks
  costs : f.batch.burn ≤ f.batch.fee
  funded : f.batch.burn ≤ f.batch.inNow
  seen : Summary v.prior.table v.now.table f.batch ss
  payments : f.batch.moved ≤ capacity → ∀ a ∈ f.payments,
    Local q s.prior.issued s.current.issued a

theorem report (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss) :
    Report q v s f ss := by
  obtain ⟨facts,localChecks⟩ := scan_facts hq h.rows.scan
  exact ⟨facts.balanced,h.distinct,h.fresh,facts.fee,facts.funded,
    summary hq tr.old.align tr.now.align h.rows,localChecks⟩

namespace Report
omit [Laws F] [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]

theorem debits_paid (tr : Tracks v s) (h : Report q v s f ss) :
    Debits s f.batch := by
  have b := h.balanced
  have nd := h.distinct
  have fresh := h.fresh
  unfold Frame.tags stamps at nd fresh
  rw [List.map_append,List.Nodup,List.pairwise_append] at nd
  rw [List.map_append] at fresh
  have o := redeemable tr.sound.priorCover (List.Subset.refl _)
    b.linksOld b.lookupOld (fun t ht => fresh t (List.mem_append.mpr (.inl ht)))
  have recent : s.recentMarks ⊆ s.marks := fun _ h => List.mem_append.mpr (.inr h)
  have n := redeemable tr.sound.currentCover recent b.linksNow b.lookupNow
    (fun t ht => fresh t (List.mem_append.mpr (.inr ht)))
  have onceO := no_double_debit b.linksOld nd.1
  have onceN := no_double_debit b.linksNow nd.2.1
  have useO := debit_exact o onceO
  have useN := debit_exact n onceN
  have hp := tr.sound.priorBound
  have hc := tr.sound.currentBound
  have pay := b.payment
  have moved := b.migration
  have burn := h.funded
  have fee := h.costs
  unfold Payment.inOld Payment.inNow at *
  exact ⟨o,n,onceO,onceN,by omega,by omega,fee,by omega,by omega⟩

theorem catalogs (tr : Tracks v s) (h : Report q v s f ss) :
    Indexed (oldAfter v (notice f ss)) (remainingOld s (materialize s f)) ∧
    Indexed (newAfter v (notice f ss)) (remainingNow s (materialize s f)) := by
  have deb := debits_paid tr h
  have seen := h.seen
  have o := debit_size deb.old deb.oldOnce
  have n := debit_size deb.now deb.nowOnce
  simp only [selected,List.length_map] at o n
  have prev := tr.old.count
  have curr := tr.now.count
  have added : Aligned (issueRecords v (notice f ss)) (materialize s f).minted := by
    simp only [issueRecords,notice,← List.map_append,award_records]
    exact seen.outputs.append (rewards _)
  have size := added.length
  have old := seen.old
  have now := seen.current
  refine ⟨⟨tr.old.align,(debit_sublist _ _).trans tr.old.sub,?_⟩,
    ⟨tr.now.align.append added, List.Sublist.append ((debit_sublist _ _).trans tr.now.sub)
      (List.Sublist.refl _),?_⟩⟩
  · change v.prior.left - total Sheet.old ss =
      (debit s.prior.left (selected f.batch.old)).length
    unfold selected
    omega
  · change v.now.left - total Sheet.now ss + (issueRecords v (notice f ss)).length =
      (debit s.current.left (selected f.batch.current) ++ (materialize s f).minted).length
    rw [List.length_append]
    unfold selected
    omega

theorem old_bound (tr : Tracks v s) (h : Report q v s f ss) :
    (remaining v (notice f ss)).Has (s.pools.prior - f.batch.moved) ∧
    v.dust.Has (s.pools.prior - f.batch.moved -
      value (remainingOld s (materialize s f)).left) := by
  have seen := (catalogs tr h).1
  have keep := population_sound seen.align seen.sub seen.count
  have eq : value (remainingOld s (materialize s f)).left + f.batch.moved =
      value s.prior.left := (debits_paid tr h).charged
  have le := tr.sound.priorBound
  have sum := keep.add tr.dust
  rw [show value (remainingOld s (materialize s f)).left +
      (s.pools.prior - value s.prior.left) = s.pools.prior - f.batch.moved by omega] at sum
  exact ⟨sum,by rw [show s.pools.prior - f.batch.moved -
    value (remainingOld s (materialize s f)).left = s.pools.prior - value s.prior.left
      by omega]; exact tr.dust⟩

theorem stock_exact (tr : Tracks v s) (h : Report q v s f ss) :
    (stockBeforeCut v (notice f ss)).Has
      (s.pools.prior - f.batch.moved + (materialize s f).master.created) := by
  have deb := debits_paid tr h
  have facts := h.seen
  have stock := tr.stock.flow f.issue f.batch.burn
  have moved := deb.gross
  have burn := deb.covered
  have eq : s.pools.stock + f.issue - f.batch.burn =
      s.pools.prior - f.batch.moved + (materialize s f).master.created := by
    simp only [Pools.stock,materialize]
    omega
  rw [eq] at stock
  unfold stockBeforeCut
  rw [show (notice f ss).burn = f.batch.burn from facts.burn]
  exact stock

theorem gross_exact (tr : Tracks v s) (h : Report q v s f ss) :
    (gross v (notice f ss)).Has (materialize s f).master.created := by
  have facts := h.seen
  have rowBound := (tr.current.add facts.gross).flow f.issue f.batch.burn
  have rest := (stock_exact tr h).sub (old_bound tr h).1
  rw [Nat.add_sub_cancel_left] at rest
  apply Range.Has.meet _ rest
  unfold byRows
  rw [show (notice f ss).burn = f.batch.burn from facts.burn]
  exact rowBound

theorem before_after (tr : Tracks v s) (h : Report q v s f ss) :
    (install v (notice f ss)).stock.Has (finish s.pools (materialize s f).master).stock ∧
    (install v (notice f ss)).current.Has (finish s.pools (materialize s f).master).current := by
  have before := stock_exact tr h
  have main := gross_exact tr h
  by_cases cut : (materialize s f).master.seal
  · have yes : (notice f ss).seal = true := decide_eq_true cut
    simp only [install,if_pos yes,finish,if_pos cut,Pools.stock,Nat.add_zero]
    exact ⟨main.clip _,Range.point _⟩
  · have no : (notice f ss).seal ≠ true := by
      intro hx
      exact cut (of_decide_eq_true hx)
    simp only [install,if_neg no,finish,if_neg cut,Pools.stock]
    exact ⟨before,main⟩

end Report

theorem debits_paid (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss) :
    Debits s f.batch := (report hq tr h).debits_paid tr

theorem recorded (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss) :
    Summary v.prior.table v.now.table f.batch ss :=
  summary hq tr.old.align tr.now.align h.rows

theorem gross_exact (hq : 2^254 ≤ q) (tr : Tracks v s) (h : Checked m s f ss) :
    (gross v (notice f ss)).Has (materialize s f).master.created :=
  (report hq tr h).gross_exact tr

end Renewal
