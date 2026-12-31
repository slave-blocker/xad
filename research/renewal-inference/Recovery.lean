import Reservation

/-! Wallet recovery on a retained branch. 'issued' models receipt
contents after correct opening. The wallet only receives its own
projection. The monetary proof does not need the additional local
tag assumptions used for recovery. -/
namespace Renewal.Recovery
open Xad

def unspent (records : List Coin) (marks : List Tag) :=
  records.filter fun c => decide (c.tag ∉ marks)

def Exact (s : State) : Prop :=
  s.prior.left = unspent s.prior.issued s.marks ∧
  s.current.left = unspent s.current.issued s.marks ∧
  ∀ c ∈ s.current.issued, c.tag ∉ s.olderMarks

def Unique (xs : List Coin) : Prop :=
  xs.Nodup ∧ ∀ x ∈ xs, ∀ y ∈ xs, x.tag = y.tag → x = y

/-- Only records in the same live window need to be distinguishable.
A new receipt must not reuse a spend marker still in the index. -/
structure Tags (s : State) (b : Block) : Prop where
  prior : Unique s.prior.issued
  current : Unique s.current.issued
  apart : ∀ c ∈ s.prior.issued, ∀ d ∈ s.current.issued, c.tag ≠ d.tag
  newTag : ∀ c ∈ b.minted, c.tag ∉ s.marks ++ b.tags

theorem start : Exact initial := by
  simp [Exact,initial,emptyStock,unspent]

theorem remove_once {xs : List Coin} (nd : xs.Nodup) (ys : List Coin) :
    debit xs ys = xs.filter (fun c => decide (c ∉ ys)) := by
  induction ys generalizing xs with
  | nil => exact (List.filter_eq_self.mpr fun _ _ => by simp).symm
  | cons y ys ih =>
    rw [debit,ih (nd.erase y),nd.erase_eq_filter y,List.filter_filter]
    apply List.filter_congr
    intro c _
    simp [and_comm]

theorem member {xs ys : List Coin} {c : Coin}
    (alone : Unique xs) (taken : ys ⊆ xs) (hc : c ∈ xs) :
    c.tag ∈ ys.map Coin.tag ↔ c ∈ ys := by
  constructor
  · intro h
    obtain ⟨d,hd,eq⟩ := List.mem_map.mp h
    exact (alone.2 d (taken hd) c hc eq) ▸ hd
  · intro h
    exact List.mem_map.mpr ⟨c,h,rfl⟩

theorem remove_marked {xs ys : List Coin} {spent added : List Tag} (nd : xs.Nodup)
    (same : ∀ c ∈ xs, c.tag ∈ added ↔ c ∈ ys) :
    debit (unspent xs spent) ys = unspent xs (spent ++ added) := by
  unfold unspent
  rw [remove_once (nd.sublist (List.filter_sublist xs)), List.filter_filter]
  apply List.filter_congr
  intro c hc
  simp [same c hc,and_comm]

theorem follow {q s b e} (hq : 2^254 ≤ q) (h : Accepted q s b e)
    (keys : Tags s b) (old : Exact s) : Exact (advance s b) := by
  have bal : Balanced s.prior.issued s.current.issued b.batch := block_balance hq h.localCheck
  have both : b.tags = (selected b.batch.old).map Coin.tag ++
      (selected b.batch.current).map Coin.tag := by
    rw [split_tags,markers_agree bal.linksOld,markers_agree bal.linksNow]
  have prior : (remainingOld s b).left =
      unspent (remainingOld s b).issued (s.marks ++ b.tags) := by
    simp only [remainingOld,old.1]
    apply remove_marked keys.prior.1
    intro c hc
    have away : c.tag ∉ (selected b.batch.current).map Coin.tag := by
      intro hit
      obtain ⟨d,hd,eq⟩ := List.mem_map.mp hit
      exact keys.apart c hc d (bal.lookupNow hd) eq.symm
    rw [both,List.mem_append,or_iff_left away]
    exact member keys.prior bal.lookupOld hc
  have now : (remainingNow s b).left =
      unspent (remainingNow s b).issued (s.marks ++ b.tags) := by
    have fresh : unspent b.minted (s.marks ++ b.tags) = b.minted :=
      List.filter_eq_self.mpr fun c hc => decide_eq_true (keys.newTag c hc)
    simp only [remainingNow,old.2.1,unspent,List.filter_append]
    unfold unspent at fresh
    rw [fresh]
    congr 1
    apply remove_marked keys.current.1
    intro c hc
    have away : c.tag ∉ (selected b.batch.old).map Coin.tag := by
      intro hit
      obtain ⟨d,hd,eq⟩ := List.mem_map.mp hit
      exact keys.apart d (bal.lookupOld hd) c hc eq
    rw [both,List.mem_append,or_iff_right away]
    exact member keys.current bal.lookupNow hc
  have young : ∀ c ∈ (remainingNow s b).issued, c.tag ∉ s.olderMarks := by
    intro c hc
    rcases List.mem_append.mp hc with left | right
    · exact old.2.2 c left
    · exact fun present => keys.newTag c right
        (List.mem_append.mpr (.inl (List.mem_append.mpr (.inl present))))
  by_cases cut : b.master.seal
  · have recent : (remainingNow s b).left =
        unspent (remainingNow s b).issued (s.recentMarks ++ b.tags) := by
      rw [now]
      apply List.filter_congr
      intro c hc
      simp [State.marks,young c hc]
    simp only [Exact,advance,if_pos cut,State.marks,List.append_nil,roll,recent]
    refine ⟨?_,rfl,by simp [emptyStock]⟩
    rw [unspent,unspent,List.filter_map]
    rfl
  · simp only [Exact,advance,if_neg cut,State.marks]
    simp only [State.marks,List.append_assoc] at prior now
    exact ⟨prior,now,young⟩

theorem retained {q xs s} (hq : 2^254 ≤ q) (run : Run q Tags initial xs s) :
    Exact s := by
  induction run with
  | start => exact start
  | extend _ h tags ih => exact follow hq h tags ih

/-- Each retained statement can be tried independently, with failed
openings omitted. There is no sender, amount table or earlier proof in
the arguments of this reader. -/
def scan {α : Type} (read : α → Option Coin) (records : List α) (marks : List Tag) :=
  unspent (records.filterMap read) marks

theorem recovered {α : Type} (read : α → Option Coin) (owns : Coin → Bool)
    {q xs s} {records : List α} (hq : 2^254 ≤ q) (run : Run q Tags initial xs s)
    (opens : records.filterMap read = (s.prior.issued ++ s.current.issued).filter owns) :
    scan read records s.marks = (s.prior.left ++ s.current.left).filter owns := by
  obtain ⟨prior,now,_⟩ := retained hq run
  rw [scan,opens,prior,now]
  simp [unspent,List.filter_append,and_comm]

/-- At the seal only the just-closed period and its spend markers are
needed. The old objects can be forgotten even for a payment in the last
master. Individual conversion preserves debit tags. -/
theorem at_cut {q s b e} (hq : 2^254 ≤ q) (ok : Accepted q s b e)
    (tags : Tags s b) (before : Exact s) (cut : b.master.seal) :
    (advance s b).prior.left =
      unspent ((s.current.issued ++ b.minted).map (scaled b.master.created))
        (s.recentMarks ++ b.tags) ∧ (advance s b).current.left = [] := by
  have prior := (follow hq ok tags before).1
  refine ⟨?_,by simp [advance,cut,emptyStock]⟩
  rw [prior]
  simp [advance,cut,State.marks,roll,remainingNow]

/-- The scan can price each opening using the public closing budget.
The exact private total plays no part in the wallet computation. -/
def restore {α : Type} (read : α → Option Coin) (records : List α)
    (marks : List Tag) (publicBudget : Nat) :=
  (scan read records marks).map (scaled publicBudget)

open OrdinalSerial (Frame materialize)

theorem restore_at_seal {α F : Type} {q s e v} {f : Frame F} {ss : List Sheet}
    (read : α → Option Coin) (owns : Coin → Bool) {records : List α}
    (hq : 2^254 ≤ q) (tr : Reservation.Agreement v s)
    (h : Report q v.tape s f ss) (ok : Reservation.Check v (notice f ss) e)
    (tags : Tags s (materialize s f)) (before : Exact s)
    (cut : (materialize s f).master.seal)
    (stable : ∀ g c, owns (scaled g c) = owns c)
    (opens : records.filterMap read =
      (s.current.issued ++ (materialize s f).minted).filter owns) :
    restore read records (s.recentMarks ++ (materialize s f).tags)
        (Reservation.header v (notice f ss)).created =
      (advance s (materialize s f)).prior.left.filter owns := by
  have closed := at_cut hq (Reservation.accepted tr h ok) tags before cut
  have price := (Reservation.price_exact tr h ok).2
  rw [restore,scan,opens,closed.1,funext price]
  simp only [unspent,List.filter_map,Function.comp_def,stable,List.filter_filter]
  congr 1
  apply List.filter_congr
  intro c _
  simp [scaled,and_comm]

/-- Spending one of two records sharing a tag makes the other invisible
to a tag-only reader. This is a limitation of recovery, independent of
the monetary inequality. -/
theorem collision (a b : Coin) (same : a.tag = b.tag) :
    debit [a,b] [a] = [b] ∧ unspent [a,b] [a.tag] = [] := by
  simp [debit,unspent,same]

end Renewal.Recovery
