import Efficiency

/-! Public record bounds and a compact representation of the extra
interval state. No cryptographic encoding is needed for either. -/
namespace Renewal
open Xad

/-- This predicate bounds public records, even the ones previously spent. -/
def Small (k : Nat) (t : Table) := ∀ r ∈ t, r.span.hi ≤ k

theorem Small.empty (k) : Small k [] := by simp [Small]

theorem Small.merge {t u : Table} {k} (a : Small k t) (b : Small k u) : Small k (t ++ u) := by
  intro r hr
  exact (List.mem_append.mp hr).elim (a r) (b r)

theorem Small.wider {t : Table} {k n} (a : Small k t) (le : k ≤ n) : Small n t :=
  fun _ h => Nat.le_trans (a _ h) le

theorem Small.price {t : Table} {k} (a : Small k t) (g) : Small k (t.map (price g)) := by
  intro r hr
  obtain ⟨x,hx,rfl⟩ := List.mem_map.mp hr
  exact Nat.le_trans (OrdinalSerial.cut_subset _ _) (a _ hx)

theorem Small.lookup {k t} (a : Small k t) (key : Nat) : (lookup key t).hi ≤ k := by
  induction t with
  | nil => exact Nat.zero_le _
  | cons r t ih =>
    have head := a r (by simp)
    have tail := ih (fun z hz => a z (by simp [hz]))
    rw [Renewal.lookup]
    split
    · exact Nat.max_le.mpr ⟨head,tail⟩
    · exact tail

theorem Small.row {k t} (a : Small k t) (ids) : (row t ids).hi ≤ k := by
  induction ids with
  | nil => exact Nat.zero_le _
  | cons i is ih => exact Nat.max_le.mpr ⟨a.lookup i,ih⟩

theorem valid_table {t cs} (a : Aligned t cs) : ∀ r ∈ t, r.span.lo ≤ r.span.hi := by
  induction a with
  | nil => simp
  | cons _ bound _ ih =>
    intro r hr
    rcases List.mem_cons.mp hr with rfl | earlier
    · exact bound.order
    · exact ih _ earlier

theorem limits_sheets {prior now : Table} (old : Small capacity prior) (ss : List Sheet) :
    Small capacity (additions prior now ss) := by
  induction ss with
  | nil => exact Small.empty _
  | cons s ss ih =>
    rw [additions]
    apply Small.merge _ ih
    intro r hr
    cases s with
    | standard =>
      obtain ⟨z,_,rfl⟩ := List.mem_map.mp hr
      exact Nat.min_le_right _ _
    | cross ps =>
      obtain ⟨z,_,rfl⟩ := List.mem_map.mp hr
      have within := old.row z.ring
      apply Nat.le_trans (Nat.sub_le _ _)
      simp only [RenewalInput.gross]
      cases z.offer with
      | none => exact within
      | some _ => exact Nat.le_trans (Nat.min_le_right _ _) within

theorem gross_limit {v b p e} (a : Audit p v b e) : (gross v b).hi ≤ capacity := by
  obtain ⟨height,_,_,cap,_⟩ := a
  have pay := next_reward_reserved v.tip
  rw [← height] at pay
  have bound : (gross v b).hi ≤ (stockBeforeCut v b).hi :=
    Nat.le_trans (Nat.min_le_right _ _) (Nat.sub_le _ _)
  simp only [stockBeforeCut,Range.flow,Notice.issuance] at bound
  omega

def Limited (v : Tape) := Small capacity v.prior.table ∧ Small capacity v.now.table

variable {F : Type} {q : Nat} {s : State} {v : Tape} {p : Policy}
variable {f : OrdinalSerial.Frame F} {ss : List Sheet} {e : Nat}

theorem fresh_limits (hq : 2^254 ≤ q) (tr : Tracks v s) (lim : Limited v)
    (h : Report q v s f ss) (ok : Audit p v (notice f ss) e) :
    Small capacity (newAfter v (notice f ss)).table := by
  have cur := h.current_exact hq tr ok
  have total : value (remainingNow s (OrdinalSerial.materialize s f)).left ≤ capacity :=
    Nat.le_trans (Nat.le_of_eq cur) (Nat.le_trans (h.gross_exact tr).2 (gross_limit ok))
  apply Small.merge lim.2
  simp only [issueRecords,notice,← List.map_append,award_records]
  apply Small.merge (limits_sheets lim.1 _)
  intro r hr
  obtain ⟨c,hc,rfl⟩ := List.mem_map.mp hr
  have mem : c ∈ (remainingNow s (OrdinalSerial.materialize s f)).left :=
    List.mem_append.mpr (.inr (List.mem_append.mpr (.inr hc)))
  exact Nat.le_trans (member_value mem) total

theorem post_limits (hq : 2^254 ≤ q) (tr : Tracks v s) (lim : Limited v)
    (h : Report q v s f ss) (ok : Audit p v (notice f ss) e) :
    Limited (install v (notice f ss)) := by
  have fresh := fresh_limits hq tr lim h ok
  unfold install; dsimp only; split
  · exact ⟨fresh.price _,Small.empty _⟩
  · exact ⟨lim.1,fresh⟩

theorem limited_branch [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Scalar.Laws F]
    {m : Encoding F q} {log xs lost} (hq : 2^254 ≤ q)
    (branch : Branch m p log xs v s lost) : Limited v := by
  induction branch with
  | genesis => exact ⟨Small.empty _,Small.empty _⟩
  | extend path h ok ih =>
    have tr := (history hq path).invariant
    exact post_limits hq tr ih (report hq tr h) ok

theorem price_resources (hq : 2^254 ≤ q) (tr : Tracks v s) (lim : Limited v)
    (h : Report q v s f ss) (ok : Audit p v (notice f ss) e)
    {r : Record} (mem : r ∈ (newAfter v (notice f ss)).table)
    {d : Nat} (den : (gross v (notice f ss)).Has d) :
    Floor.steps (max retainedLimit d) retainedLimit ≤ 76 ∧
    Floor.Safe (r.span.hi+1-r.span.lo) (max retainedLimit d)
      retainedLimit (r.span.lo*retainedLimit) :=
  Floor.cost_resources (valid_table (h.catalogs tr).2.align _ mem)
    (fresh_limits hq tr lim h ok _ mem) (Nat.le_trans den.2 (gross_limit ok))

/-- Each inclusive pair fits in 76 bits. A byte-aligned table can use
10 bytes for such a pair in addition to the pre-existing slot index. -/
def store (a : Range) := 2^38 * a.hi + a.lo
def read (n : Nat) : Range := ⟨n % 2^38,n / 2^38⟩

theorem pair_roundtrip (a : Range) (ord : a.lo ≤ a.hi) (lim : a.hi ≤ capacity) :
    store a < 2^76 ∧ read (store a) = a := by
  have small : a.lo < 2^38 := Nat.lt_of_le_of_lt (Nat.le_trans ord lim) (by decide)
  have size := Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.mul_le_mul_left (2^38) lim)
    (Nat.le_trans ord lim)) (by decide : 2^38 * capacity + capacity < 2^76)
  refine ⟨size,?_⟩
  rw [read,store,Nat.mul_add_mod,Nat.mul_add_div (by decide : 0 < 2^38),
    Nat.mod_eq_of_lt small,Nat.div_eq_of_lt small,Nat.add_zero]

end Renewal
