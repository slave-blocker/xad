import Capacity.Selection

/-! Exact counting of fitting rank subsets, conditional on a fixed catalog
and a fixed amount of unused backing. No random-number generator model. -/
namespace Renewal.Capacity

/-- All eligible sets of k ranks in index order. Each head is either
skipped or used once. Only small examples should enumerate these lists. -/
def picks (ok : Nat → Bool) : Nat → List Nat → List (List Nat)
  | 0, _ => [[]]
  | _ + 1, [] => []
  | k + 1, i :: xs => picks ok (k + 1) xs ++
      if ok i then (picks ok k xs).map (i :: ·) else []

theorem picks_spec {ok : Nat → Bool} {k : Nat} {xs ys : List Nat} :
    ys ∈ picks ok k xs ↔ Pick ok k xs ys := by
  induction xs generalizing k ys with
  | nil =>
    cases k <;> cases ys <;> simp [picks,Pick]
  | cons i xs ih =>
    cases k with
    | zero => cases ys <;> simp [picks,Pick]
    | succ k =>
      rw [picks,List.mem_append,ih]
      constructor
      · rintro (⟨sub,len,each⟩ | taken)
        · exact ⟨sub.cons i,len,each⟩
        · split at taken
          · rename_i good
            obtain ⟨tail,mem,rfl⟩ := List.mem_map.mp taken
            obtain ⟨sub,len,each⟩ := ih.mp mem
            exact ⟨sub.cons₂ i,by simp [len],List.forall_mem_cons.mpr ⟨good,each⟩⟩
          · simp at taken
      · rintro ⟨sub,len,each⟩
        rcases List.sublist_cons_iff.mp sub with skip | ⟨tail,rfl,part⟩
        · exact Or.inl ⟨skip,len,each⟩
        · obtain ⟨good,rest⟩ := List.forall_mem_cons.mp each
          right
          rw [if_pos good]
          exact List.mem_map.mpr ⟨tail,ih.mpr ⟨part,by simpa using len,rest⟩,rfl⟩

theorem prepend_unique (i : Nat) (ys : List (List Nat)) (unique : ys.Nodup) :
    (ys.map (i :: ·)).Nodup := by
  induction ys with
  | nil => simp
  | cons y ys ih =>
    obtain ⟨outside,tail⟩ := List.nodup_cons.mp unique
    simp [outside,ih tail]

theorem picks_unique {xs : List Nat} (unique : xs.Nodup) (ok : Nat → Bool) (k : Nat) :
    (picks ok k xs).Nodup := by
  induction xs generalizing k with
  | nil => cases k <;> simp [picks]
  | cons i xs ih =>
    obtain ⟨outside,tail⟩ := List.nodup_cons.mp unique
    cases k with
    | zero => simp [picks]
    | succ k =>
      rw [picks]
      split
      · apply List.pairwise_append.mpr
        refine ⟨ih tail _,prepend_unique _ _ (ih tail _),?_⟩
        intro a ha b hb eq
        obtain ⟨ys,_,rfl⟩ := List.mem_map.mp hb
        subst a
        exact outside ((picks_spec.mp ha).1.subset (by simp))
      · simpa using ih tail (k+1)

def falling : Nat → Nat → Nat
  | _, 0 => 1
  | n, k + 1 => n * falling (n - 1) k

def factorial : Nat → Nat
  | 0 => 1
  | k + 1 => (k + 1) * factorial k

def choose (n k : Nat) := falling n k / factorial k

theorem factorial_positive (k : Nat) : 0 < factorial k := by
  induction k with
  | zero => decide
  | succ k ih => exact Nat.mul_pos (Nat.succ_pos _) ih

theorem falling_positive (n k : Nat) : 0 < falling n k ↔ k ≤ n := by
  induction k generalizing n with
  | zero => simp [falling]
  | succ k ih =>
    cases n with
    | zero => simp [falling]
    | succ n => simp [falling,Nat.mul_pos_iff_of_pos_left,ih]

theorem falling_last (n k : Nat) :
    falling n (k+1) = (n-k) * falling n k := by
  induction k generalizing n with
  | zero => simp [falling]
  | succ k ih =>
    cases n with
    | zero => simp [falling]
    | succ n =>
      rw [Nat.succ_sub_succ_eq_sub,falling,Nat.add_sub_cancel,ih,falling,
        Nat.add_sub_cancel,Nat.mul_left_comm]

theorem falling_pascal (n k : Nat) :
    falling n (k+1) + (k+1) * falling n k = falling (n+1) (k+1) := by
  rw [falling_last n k,←Nat.add_mul,falling,Nat.add_sub_cancel]
  by_cases le : k ≤ n
  · rw [show n - k + (k+1) = n+1 by omega]
  · have zero : falling n k = 0 := by
      have := falling_positive n k
      omega
    simp [zero]

theorem picks_ordered (ok : Nat → Bool) (k : Nat) (xs : List Nat) :
    (picks ok k xs).length * factorial k = falling (xs.filter ok).length k := by
  induction xs generalizing k with
  | nil => cases k <;> simp [picks,falling,factorial]
  | cons i xs ih =>
    cases k with
    | zero => simp [picks,falling,factorial]
    | succ k =>
      by_cases good : ok i = true
      · rw [picks,if_pos good,List.length_append,List.length_map,Nat.add_mul,ih,
          factorial,Nat.mul_left_comm (picks ok k xs).length,ih,List.filter_cons_of_pos good,
          List.length_cons,falling_pascal]
      · simp [picks,good,ih]

theorem picks_count (ok : Nat → Bool) (k : Nat) (xs : List Nat) :
    (picks ok k xs).length = choose (xs.filter ok).length k := by
  rw [choose,←picks_ordered,Nat.mul_div_cancel _ (factorial_positive k)]

theorem choose_positive (n k : Nat) : 0 < choose n k ↔ k ≤ n := by
  have length : ((List.range n).filter (fun _ => true)).length = n := by
    rw [List.filter_eq_self.mpr (by simp),List.length_range]
  have h := picks_ordered (fun _ => true) k (List.range n)
  rw [picks_count,length] at h
  rw [←falling_positive,←h]
  exact ⟨fun pos => Nat.mul_pos pos (factorial_positive k),Nat.pos_of_mul_pos_right⟩

def pairs {α β : Type} : List α → List β → List (α × β)
  | [], _ => []
  | x :: xs, ys => ys.map (fun y => (x,y)) ++ pairs xs ys

theorem pairs_spec {α β : Type} {x : α} {y : β} {xs : List α} {ys : List β} :
    (x,y) ∈ pairs xs ys ↔ x ∈ xs ∧ y ∈ ys := by
  induction xs with
  | nil => simp [pairs]
  | cons a xs ih =>
    simp [pairs,ih]
    simp [or_and_right,eq_comm,and_comm]

theorem pairs_count {α β : Type} (xs : List α) (ys : List β) :
    (pairs xs ys).length = xs.length * ys.length := by
  induction xs with
  | nil => simp [pairs]
  | cons x xs ih => simp [pairs,ih,Nat.succ_mul,Nat.add_comm]

theorem pairs_unique {α β : Type} {xs : List α} {ys : List β}
    (left : xs.Nodup) (right : ys.Nodup) : (pairs xs ys).Nodup := by
  induction xs with
  | nil => simp [pairs]
  | cons a xs ih =>
    obtain ⟨outside,tail⟩ := List.nodup_cons.mp left
    rw [pairs]
    apply List.pairwise_append.mpr
    refine ⟨?_,ih tail,?_⟩
    · clear ih
      induction ys with
      | nil => simp
      | cons y ys ih =>
        obtain ⟨fresh,rest⟩ := List.nodup_cons.mp right
        simp [ih rest]
        exact fun _ h eq => fresh (eq.symm ▸ h)
    · intro u hu v hv eq
      obtain ⟨y,_,rfl⟩ := List.mem_map.mp hu
      subst v
      exact outside (pairs_spec.mp hv).1

namespace Roster

def draws (r : Roster) (ok : Nat → Bool) :=
  pairs (picks ok r.first r.same) (picks ok r.fallback r.other)

def winners (r : Roster) (budget : Nat) :=
  if r.safe budget r.real then r.draws (r.safe budget) else []

def numerator (r : Roster) (budget : Nat) : Nat :=
  if r.safe budget r.real then
    choose (r.same.filter (r.safe budget)).length r.first *
    choose (r.other.filter (r.safe budget)).length r.fallback
  else 0

def denominator (r : Roster) : Nat :=
  choose r.same.length r.first * choose r.other.length r.fallback

variable {r : Roster} {c : Context} {used : Nat} {xs ys : List Nat}

theorem distinct_draws (ok : r.Valid) (test : Nat → Bool) : (r.draws test).Nodup := by
  have nd := (List.nodup_cons.mp ok.distinct).2
  obtain ⟨left,right,_⟩ := List.pairwise_append.mp nd
  exact pairs_unique (picks_unique left _ _) (picks_unique right _ _)

theorem winning_iff (ok : r.Valid) :
    (xs,ys) ∈ r.winners (c.room - used) ↔
      (xs,ys) ∈ r.draws (fun _ => true) ∧ r.passes c used (r.real :: (xs ++ ys)) := by
  unfold winners
  constructor
  · intro win
    split at win
    · rename_i real
      obtain ⟨hx,hy⟩ := pairs_spec.mp win
      obtain ⟨subx,lenx,eachx⟩ := picks_spec.mp hx
      obtain ⟨suby,leny,eachy⟩ := picks_spec.mp hy
      have allids := (subx.append suby).cons₂ r.real
      refine ⟨pairs_spec.mpr ⟨picks_spec.mpr ⟨subx,lenx,by simp⟩,
        picks_spec.mpr ⟨suby,leny,by simp⟩⟩,(passes_iff ok allids.subset).mpr
          ⟨by simp,?_,ok.distinct.sublist allids,?_⟩⟩
      · simp only [List.length_cons,List.length_append,lenx,leny,fallback,first]
        omega
      · simp only [List.forall_mem_cons,List.forall_mem_append]
        exact ⟨real,eachx,eachy⟩
    · simp at win
  · rintro ⟨draw,pass⟩
    obtain ⟨hx,hy⟩ := pairs_spec.mp draw
    obtain ⟨subx,lenx,_⟩ := picks_spec.mp hx
    obtain ⟨suby,leny,_⟩ := picks_spec.mp hy
    have allowed := ((passes_iff ok ((subx.append suby).cons₂ r.real).subset).mp pass).2.2.2
    simp only [List.forall_mem_cons,List.forall_mem_append] at allowed
    rw [if_pos allowed.1]
    exact pairs_spec.mpr ⟨picks_spec.mpr ⟨subx,lenx,allowed.2.1⟩,
      picks_spec.mpr ⟨suby,leny,allowed.2.2⟩⟩

theorem counts (r : Roster) (budget : Nat) :
    (r.winners budget).length = r.numerator budget ∧
    (r.draws (fun _ => true)).length = r.denominator := by
  constructor
  · unfold winners numerator
    split <;> simp [draws,pairs_count,picks_count]
  · have full : ∀ l : List Nat, l.filter (fun _ => true) = l :=
      fun _ => List.filter_eq_self.mpr (by simp)
    simp only [draws,pairs_count,picks_count,full,denominator]

theorem enough_candidates (r : Roster) :
    0 < r.denominator ↔ 15 ≤ r.same.length + r.other.length := by
  unfold denominator
  have product : ∀ a b : Nat, 0 < a*b ↔ 0 < a ∧ 0 < b :=
    fun _ _ => ⟨fun h => ⟨Nat.pos_of_mul_pos_right h,Nat.pos_of_mul_pos_left h⟩,
      fun h => Nat.mul_pos h.1 h.2⟩
  rw [product,choose_positive,choose_positive]
  unfold fallback first
  omega

theorem positive_count (ok : r.Valid) :
    0 < r.numerator (c.room - used) ↔ r.walletRing c used := by
  rw [wallet_iff ok,numerator]
  split
  · rename_i real
    simp only [real,true_and,←choose_positive]
    exact ⟨fun h => ⟨Nat.pos_of_mul_pos_right h,Nat.pos_of_mul_pos_left h⟩,
      fun h => Nat.mul_pos h.1 h.2⟩
  · rename_i blocked
    simp [blocked]

end Roster

end Renewal.Capacity
