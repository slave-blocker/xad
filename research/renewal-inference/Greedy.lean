import Packing

/-! The constructive reverse-greedy writer, and canonical padding only
when a positive-weight layout of the large shape is impossible. -/
namespace Renewal.Uniform
open Xad Xad.Classic Renewal.Packing

def greedy : List Place → Nat → Nat × List Digit
  | [], x => (x,[])
  | p :: ps, x =>
    let (rest, ds) := greedy ps x
    let d := min (rest/p.weight) p.top
    (rest-p.weight*d,⟨p.top,p.weight,d⟩::ds)

theorem greedy_step {x p w d : Nat} (pos : 1 ≤ w) (fits : w ≤ p) (inside : x < p+d*w) :
    w * min (x/w) d ≤ x ∧ x - w * min (x/w) d < p := by
  have enough := Nat.le_trans (Nat.mul_le_mul_left w (Nat.min_le_left (x/w) d))
    (Nat.mul_div_le x w)
  refine ⟨enough,?_⟩
  by_cases small : x/w ≤ d
  · rw [Nat.min_eq_left small]
    have := Nat.div_add_mod x w
    have := Nat.mod_lt x pos
    omega
  · rw [Nat.min_eq_right (by omega),Nat.mul_comm]; omega

theorem greedy_correct {ps p n x} (ok : Plan p n ps) (inside : x < n) :
    let (r,ds) := greedy ps x
    r < p ∧ ds.map shape = ps ∧ (∀ d ∈ ds, d.digit ≤ d.top) ∧ r+total Digit.term ds = x := by
  induction ok with
  | done => exact ⟨inside,rfl,by simp,rfl⟩
  | @add p n w d ps pos fits _ _ ih =>
    obtain ⟨bound,same,valid,totalEq⟩ := ih inside
    obtain ⟨enough,small⟩ := greedy_step pos fits bound
    simp only [greedy,List.map_cons,total_cons]
    refine ⟨small,by rw [same]; rfl,?_,?_⟩
    · intro a ha
      rcases List.mem_cons.mp ha with rfl | tail
      · exact Nat.min_le_right _ _
      · exact valid a tail
    · simp only [Digit.term]
      omega

def schedule (n : Nat) := if n < 73 then places (n-1) else placesFor n

theorem scheduled {n : Nat} (lo : 0 < n) (hi : n ≤ capacity) :
    Plan 1 n (schedule n) := by
  unfold schedule; split
  · have ok := all_maxima (top := n-1) (by omega)
    rw [Nat.sub_add_cancel lo] at ok
    exact ok
  · exact (layout (by omega) hi).1

theorem writes {n x : Nat} (hi : n ≤ capacity) (inside : x < n) :
    let (r,ds) := greedy (schedule n) x
    r = 0 ∧ ds.map shape = schedule n ∧ (∀ d ∈ ds, d.digit ≤ d.top) ∧
      total Digit.term ds = x := by
  obtain ⟨small,eq,valid,sum⟩ := greedy_correct (scheduled (by omega) hi) inside
  exact ⟨by omega,eq,valid,by omega⟩

theorem width_bound (rs : List Nat) : width rs ≤ 16 := by
  suffices ∀ f x, widthAux f x ≤ f from this _ _
  intro f
  induction f with
  | zero => intro; exact Nat.le_refl _
  | succ f ih =>
    intro x; rw [widthAux]
    split
    · exact Nat.zero_le _
    · exact Nat.succ_le_succ (ih _)

theorem packed_limit (heads : List Nat) :
    packed heads ≤ 47*heads.length + (heads.length+18)/19*16 := by
  apply Nat.add_le_add_left
  simpa only [List.length_range] using total_bound
    (fun i => width ((heads.drop (19*i)).take 19)) (List.range ((heads.length+18)/19))
    16 (fun i _ => width_bound _)

def tiny (n : Nat) := (places (n-1)).map Place.top

set_option maxRecDepth 8192 in
theorem tiny_shapes :
    (List.range 73).all (fun n => decide ((column (tiny n)).length ≤ 32)) = true := by
  decide

theorem tiny_fits {n : Nat} (small : n < 73) :
    packed (single (tiny n)) ≤ 8728 ∧ packed (converted (tiny n) pattern) ≤ 13689 := by
  have short := of_decide_eq_true ((List.all_eq_true.mp tiny_shapes) n (List.mem_range.mpr small))
  have a : (single (tiny n)).length = 91 + (column (tiny n)).length := by
    change (selector ++ ((g2 2 ++ g1 6) ++ (column (tiny n) ++ []))).length = _
    rw [List.append_nil,List.length_append,List.length_append,← Nat.add_assoc]
    rfl
  have b : (converted (tiny n) pattern).length = 104 + (single (tiny n)).length :=
    List.length_append (g1 2 ++ fields pattern 1) _
  have first := packed_limit (single (tiny n))
  have second := packed_limit (converted (tiny n) pattern)
  omega

def actual (n : Nat) (prior : Bool) :=
  let tops := (schedule n).map Place.top
  if prior then packed (converted tops pattern) else packed (single tops)

def target (prior : Bool) := if prior then 13689 else 8728

/-- Only the tiny cases can require padding. The public plan still
reveals the cap and the number of active rows. -/
theorem fixed_envelope {n : Nat} (hi : n ≤ capacity) (prior : Bool) :
    actual n prior + (target prior - actual n prior) = target prior ∧
    (73 ≤ n → actual n prior = target prior) := by
  by_cases small : n < 73
  · have fits : actual n prior ≤ target prior := by
      cases prior with
      | false => simpa only [actual,schedule,if_pos small,target,tiny,Bool.false_eq_true,
          if_false] using (tiny_fits small).1
      | true => simpa only [actual,schedule,if_pos small,target,tiny,if_true] using
          (tiny_fits small).2
    exact ⟨Nat.add_sub_of_le fits,by omega⟩
  · have eq : actual n prior = target prior := by
      have fixed := uniform_bytes (by omega : 73 ≤ n) hi
      cases prior <;> simp only [actual,schedule,if_neg small,target,Bool.false_eq_true,
        if_false,if_true,fixed.1,fixed.2]
    omega

end Renewal.Uniform
