import Xad.Progress
import Xad.Alphabets
import Xad.Funding
import Xad.Unbound

/-! Single entry point for the XAD conservation proofs. -/
namespace Xad

/-- Scalar modulus used by the monetary layer in the pinned implementation. -/
def scalarModulus : Nat :=
  0x73eda753299d7d483339d80809a1d80553bda402fffe5bfeffffffff00000001

theorem modulus_checked : 2^254 ≤ scalarModulus := by decide

/-- On exact interpreted equations, the extra mathematical funding gate
and the arithmetic replay both succeed on every finite accepted path. -/
theorem conservation {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q} {m : Encoding F q} {xs t}
    (hq : 2^254 ≤ q) (run : VerifiedRun m xs t) :
    WithFunding q xs t ∧ Matched q xs t ∧
    t.outstanding ≤ t.pools.stock ∧ t.pools.stock ≤ capacity ∧
    alarm true genesis (xs.map (fun entry => (entry.1.master,entry.2))) t.pools = false ∧
    ∃ issued removed, PublicRun genesis (xs.map (fun entry => (entry.1.master, entry.2)))
      t.pools issued removed ∧ issued = t.pools.stock + removed := by
  obtain ⟨matching, covered, cap, pub⟩ := from_rows_to_stock hq run
  exact ⟨(funding_gate_iff hq).mpr (to_run hq run), matching, covered, cap,
    healthy_verified hq run, pub⟩

end Xad
