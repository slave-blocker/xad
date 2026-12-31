import Larger
import Limits
import Fixtures
import Rings
import Column
import Serials
import Offsets
import Single
import Stored
import Ceiling
import Exposure.Hidden
import Exposure.Limits
import Exposure.Extrema
import Recovery
import Recurring
import V15
import Capacity.Pressure
import Capacity.Outlook

/-! Public entry points for the verification suite. -/
namespace Renewal
open Xad

/-- Last composition. The indexed public execution, payment-checked
reference ledger, monetary bounds and exact accumulated losses agree
on every branch satisfying the stated mathematical equations. -/
theorem verified_execution {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
    [Scalar.Laws F] {q : Nat} {m : Encoding F q} {log p xs v s removed}
    (hq : 2^254 ≤ q) (run : Branch m p log xs v s removed) :
    Fast.replay p (Fast.compact start) log = some (Fast.compact v) ∧
    s.outstanding ≤ s.pools.stock ∧ s.pools.stock ≤ v.stock.hi ∧
    v.stock.hi + miningReserve v.tip ≤ capacity ∧
    issued log = s.pools.stock + removed ∧
    ((Range.exact (issued log)).sub v.stock).Has removed ∧
    Limited v ∧ Matched q xs s ∧ Accurate s (Xad.history xs) := by
  obtain ⟨num,backed,upper,room,sum,bound,matched,marks⟩ := conservation hq run
  exact ⟨by rw [Fast.replay_eq,num]; rfl,backed,upper,room,sum,bound,
    limited_branch hq run,matched,marks⟩

end Renewal
