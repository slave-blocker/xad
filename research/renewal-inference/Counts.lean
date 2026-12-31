import Payments

/-! Lower and upper certificates for the sum of an unknown sublist
whose length is public. Repeated intervals and equal amounts count with
multiplicity. The proof never needs the slots of the surviving credits. -/
namespace Renewal
open Xad

def capped (p : Nat) (r : Record) := min r.span.lo p
def excess (p : Nat) (r : Record) := r.span.hi - p

def residual (t : Table) (k p : Nat) : Range :=
  ⟨total (capped p) t - (t.length-k)*p, total (excess p) t + k*p⟩

theorem residual_sound {issued live : List Coin} {t : Table}
    (a : Aligned t issued) (survives : live.Sublist issued) (p : Nat) :
    (residual t live.length p).Has (value live) := by
  induction survives generalizing t with
  | slnil =>
    cases a
    simp [residual,Range.Has,value]
  | @cons l r x sub ih =>
    cases a with
    | @cons rs _ e _ _ bound tail =>
      have h := ih tail
      have count := Nat.le_trans sub.length_le (Nat.le_of_eq tail.length.symm)
      have eq : rs.length + 1 - l.length = rs.length - l.length + 1 := by omega
      simp only [residual,Range.Has,List.length_cons,eq,Nat.succ_mul,total_cons,capped,excess]
        at h ⊢
      omega
  | @cons₂ l r x _ ih =>
    cases a with
    | @cons rs _ e _ _ bound tail =>
      have h := ih tail
      have atom := bound.1
      have large := bound.2
      simp only [residual,Range.Has,List.length_cons,Nat.succ_sub_succ_eq_sub,Nat.succ_mul,
        value,total_cons,capped,excess] at h ⊢
      omega

/-- The outer hull complements the fixed thresholds when all credits
are small but neither reward denomination is a useful dividing point. -/
def extrema (t : Table) := t.foldl (fun b r => b.hull r.span) Range.empty

def copies (b : Range) (k : Nat) : Range := ⟨k*b.lo,k*b.hi⟩

theorem keep_hull {x b} (h : Range.Has b x) (t : Table) :
    (t.foldl (fun b r => b.hull r.span) b).Has x := by
  induction t generalizing b with
  | nil => exact h
  | cons r _ ih => exact ih (h.left r.span)

theorem covered_by_hull {cs : List Coin} {t : Table} (align : Aligned t cs)
    {c : Coin} (mem : c ∈ cs) : (extrema t).Has c.atoms := by
  suffices ∀ b : Range, (t.foldl (fun b r => b.hull r.span) b).Has c.atoms from this _
  induction align with
  | nil => simp at mem
  | cons _ seen _ ih =>
    intro b
    rcases List.mem_cons.mp mem with rfl | tail
    · exact keep_hull (seen.right b) _
    · exact ih tail _

theorem copies_bound {cs : List Coin} {b : Range} (h : ∀ c ∈ cs, b.Has c.atoms) :
    (copies b cs.length).Has (value cs) := by
  induction cs with
  | nil => simp [copies,Range.Has,value]
  | cons c cs ih =>
    have step := (h c (by simp)).add (ih (fun z hz => h z (by simp [hz])))
    simp only [copies,Range.Has,Range.add,List.length_cons,Nat.succ_mul,value,total_cons] at step ⊢
    omega

/-- 0 gives the sum of all maxima. The other fixed thresholds correspond
to one atom, tail and early reward slots. At k=0 the result is exact. -/
def population (t : Table) (k : Nat) : Range :=
  if k = 0 then .exact 0 else
    (copies (extrema t) k).meet <| (residual t k 0).meet ((residual t k 1).meet ((residual t k 375).meet
      ((residual t k 16500).meet (residual t k capacity))))

theorem population_sound {issued live : List Coin} {t : Table} {k : Nat}
    (a : Aligned t issued) (survives : live.Sublist issued) (count : k = live.length) :
    (population t k).Has (value live) := by
  subst k
  unfold population
  split
  · rename_i h
    rw [List.eq_nil_of_length_eq_zero h]
    exact Range.point _
  · have ok := residual_sound a survives
    have box := copies_bound (cs := live) (fun _ hx => covered_by_hull a (survives.subset hx))
    exact box.meet <| (ok 0).meet ((ok 1).meet ((ok 375).meet ((ok 16500).meet (ok capacity))))

theorem debit_size {stock xs : List Coin} (sub : xs ⊆ stock) (once : xs.Nodup) :
    (debit stock xs).length + xs.length = stock.length := by
  induction xs generalizing stock with
  | nil => simp [debit]
  | cons c cs ih =>
    obtain ⟨fresh,nd⟩ := List.nodup_cons.mp once
    have mem := sub (show c ∈ c::cs by simp)
    have h := ih (rest_available sub fresh) nd
    rw [List.length_erase_of_mem mem] at h
    have pos := List.length_pos_of_mem mem
    simp only [debit,List.length_cons]
    omega

theorem debit_sublist (stock xs : List Coin) : (debit stock xs).Sublist stock := by
  induction xs generalizing stock with
  | nil => exact List.Sublist.refl _
  | cons c cs ih => exact (ih _).trans (List.erase_sublist _ _)

/-- The lower estimate is exact at a threshold separating the cheapest
k records from all remaining records. The ordering is a proof device. -/
theorem threshold_lower (cheap expensive : Table) (p : Nat)
    (low : ∀ r ∈ cheap, r.span.lo ≤ p) (high : ∀ r ∈ expensive, p ≤ r.span.lo) :
    (residual (cheap ++ expensive) cheap.length p).lo =
      total (fun r => r.span.lo) cheap := by
  have a : total (capped p) cheap = total (fun r => r.span.lo) cheap := by
    induction cheap with
    | nil => rfl
    | cons r rs ih =>
      rw [total_cons,total_cons,ih (fun z hz => low z (by simp [hz]))]
      rw [capped,Nat.min_eq_left (low r (by simp))]
  have b : total (capped p) expensive = expensive.length * p := by
    induction expensive with
    | nil => simp
    | cons r rs ih =>
      rw [total_cons,ih (fun z hz => high z (by simp [hz])),capped,
        Nat.min_eq_right (high r (by simp)),List.length_cons,Nat.succ_mul,Nat.add_comm]
  simp only [residual,total_append,a,b,List.length_append,Nat.add_sub_cancel_left,
    Nat.add_sub_cancel]

theorem threshold_upper (large small : Table) (p : Nat)
    (above : ∀ r ∈ large, p ≤ r.span.hi) (below : ∀ r ∈ small, r.span.hi ≤ p) :
    (residual (large ++ small) large.length p).hi =
      total (fun r => r.span.hi) large := by
  have a : total (excess p) large + large.length * p = total (fun r => r.span.hi) large := by
    induction large with
    | nil => simp
    | cons r rs ih =>
      have h := ih (fun z hz => above z (by simp [hz]))
      have bound := above r (by simp)
      simp only [total_cons,excess,List.length_cons,Nat.succ_mul]
      omega
  have b : total (excess p) small = 0 := by
    induction small with
    | nil => rfl
    | cons r rs ih =>
      rw [total_cons,ih (fun z hz => below z (by simp [hz])),excess,
        Nat.sub_eq_zero_of_le (below r (by simp)),Nat.add_zero]
  simp only [residual,total_append,b,Nat.add_zero,a]

/-- At most one atom less than the number of unspent credits can
remain as unallocated backing after independent floors. -/
theorem floor_deficit (cs : List Coin) (k g : Nat) (pos : g > 0) :
    value cs * k ≤ total (fun c => c.atoms * k / g) cs * g + cs.length * (g-1) := by
  induction cs with
  | nil => simp [value]
  | cons c cs ih =>
    have rem := Nat.mod_lt (c.atoms*k) pos
    have id := Nat.div_add_mod (c.atoms*k) g
    rw [Nat.mul_comm g] at id
    simp only [value,total_cons,Nat.add_mul,List.length_cons,Nat.succ_mul] at ih ⊢
    omega

def dustBound (g k : Nat) : Range :=
  if g ≤ retainedLimit then .exact 0 else ⟨0,k-1⟩

theorem dust_sound (cs : List Coin) {g : Nat} (exactTotal : value cs = g) :
    (dustBound g cs.length).Has (min g retainedLimit - value (cs.map (scaled g))) := by
  simp only [value,total_map,scaled]
  unfold dustBound
  split
  · rename_i small
    simp only [cutAmount,if_pos small,Nat.min_eq_left small]
    change (Range.exact 0).Has (g - value cs)
    rw [exactTotal,Nat.sub_self]
    exact Range.point _
  · rename_i large
    have pos : g > 0 := by omega
    have rem := floor_deficit cs retainedLimit g pos
    have len : 0 < cs.length := by
      cases cs with
      | nil => simp [value] at exactTotal; omega
      | cons => simp
    rw [exactTotal,Nat.mul_comm g retainedLimit] at rem
    let x := total (fun c : Coin => c.atoms * retainedLimit / g) cs
    have strict : retainedLimit < x + cs.length := by
      apply Nat.lt_of_mul_lt_mul_right (a := g)
      rw [Nat.add_mul]
      have h : cs.length * (g-1) < cs.length * g :=
        Nat.mul_lt_mul_of_pos_left (by omega) len
      exact Nat.lt_of_le_of_lt rem (Nat.add_lt_add_left h _)
    simp only [cutAmount,if_neg large,Nat.min_eq_right (Nat.le_of_not_le large),Range.Has]
    exact ⟨Nat.zero_le _,show retainedLimit-x ≤ cs.length-1 by omega⟩

end Renewal
