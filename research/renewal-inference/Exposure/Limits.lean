import Exposure.Reach

/-! The improved scanner preserves the solo examples and still cannot
resolve genuinely ambiguous cutoff prices. Both facts hold for every
fixed public pivot and both policies. -/
namespace Renewal.Exposure
open Xad Families Availability

theorem private_family {q : Nat} (hq : 2^254 ≤ q) (p policy) :
    (∀ a ∈ logAt 12, Basic a) ∧
    ∃ z, replay policy p (resume start) (logAt 12) = some z ∧
      ∀ x, 25 ≤ x → x ≤ 16498 → ∃ xs s,
        Realized q (logAt 12) xs z.tape s ∧ Valid p z s ∧ Matched q xs s ∧
        s.pools.stock = 2073600000 + (x-22) ∧
        coin 12 0 (x-24) ∈ s.prior.left ∧ (coin 12 0 (x-24)).tag ∉ s.marks := by
  obtain ⟨_,_,plain,v,_,many⟩ := twelve hq
  obtain ⟨_,_,exampleRun,_⟩ := many 25 (by decide) (by decide)
  obtain ⟨z,pass,eq,_⟩ := realized hq exampleRun p policy
  subst v
  refine ⟨plain,z,pass,?_⟩
  intro x lo hi
  obtain ⟨xs,s,run,matchable,_,amount,live,fresh⟩ := many x lo hi
  obtain ⟨w,parsed,_,tr⟩ := realized hq run p policy
  have same := Option.some.inj (parsed.symm.trans pass)
  subst w
  exact ⟨xs,s,run,tr,matchable,amount,live,fresh⟩

theorem still_blocked {q delay : Nat} (hq : 2^254 ≤ q) (lt : delay < 327) (p policy) :
    let d := completed+delay
    ∃ z s t, Pair q d (past delay) z.tape s t ∧
      replay policy p (resume start) (past delay) = some z ∧
      Valid p z s ∧ Valid p z t ∧ check policy p z (publicView d) 0 = none := by
  obtain ⟨v,s,t,pair⟩ := histories hq lt
  obtain ⟨_,left⟩ := pair.low.valid
  obtain ⟨_,right⟩ := pair.high.valid
  obtain ⟨z,pass,eq,tr⟩ := reachable hq left p policy
  obtain ⟨w,pass',_,tr'⟩ := reachable hq right p policy
  have same := Option.some.inj (pass'.symm.trans pass)
  subst w
  subst v
  refine ⟨z,s,t,pair,pass,tr,tr',?_⟩
  have low := estimate_contains tr ⟨pair.left.proof,
    read_many hq tr.track pair.left.proof pair.left.shape⟩ policy
  have high := estimate_contains tr' ⟨pair.right.proof,
    read_many hq tr'.track pair.right.proof pair.right.shape⟩ policy
  have refused : ¬ Approved policy p z (publicView (completed+delay)) 0 := by
    intro ok
    exact conflict pair.endLow pair.endHigh low high policy _ _ ok.2.2.2.2.2.2.2.2.2.1
  rw [check,if_neg refused]

end Renewal.Exposure
