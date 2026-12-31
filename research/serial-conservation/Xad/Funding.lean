import Xad.History
import Xad.Observation

/-! A value constraint for every collection of downstream uses.
Different epochs refer to a common origin through the stable slot and
debit tag. Amounts may have been rounded down in the meantime. -/
namespace Xad

def Draws (c : Coin) (origin : List Coin) :=
  ∃ o ∈ origin, o.slot = c.slot ∧ o.tag = c.tag ∧ c.atoms ≤ o.atoms

theorem reduced_value (gross n : Nat) : cutAmount gross n ≤ n := by
  unfold cutAmount
  split
  · exact Nat.le_refl _
  · next h =>
    have pos : 0 < gross := by have := retained_positive; omega
    have le := Nat.mul_le_mul_left n (Nat.le_of_not_ge h)
    apply Nat.le_of_mul_le_mul_left _ pos
    rw [Nat.mul_comm gross, Nat.mul_comm gross]
    exact Nat.le_trans (Nat.div_mul_le_self _ _) le

theorem reduced_draw {c : Coin} {pool} (hc : Draws c pool) (gross : Nat) :
    Draws (scaled gross c) pool := by
  obtain ⟨o, ho, slot, tag, le⟩ := hc
  exact ⟨o, ho, slot, tag, Nat.le_trans (reduced_value gross _) le⟩

theorem origin_bound {cs origin : List Coin} (once : (cs.map Coin.tag).Nodup)
    (fromHere : ∀ c ∈ cs, Draws c origin) : value cs ≤ value origin := by
  induction cs generalizing origin with
  | nil => exact Nat.zero_le _
  | cons c cs ih =>
    obtain ⟨fresh, tail⟩ := List.nodup_cons.mp once
    obtain ⟨o, ho, _, tag, le⟩ := fromHere c (by simp)
    have rest : ∀ y ∈ cs, Draws y (origin.erase o) := by
      intro y hy
      obtain ⟨z, hz, slot, tz, upper⟩ := fromHere y (by simp [hy])
      have distinct : z ≠ o := by
        intro eq
        subst z
        exact fresh (List.mem_map.mpr ⟨y, hy, tz.symm.trans tag⟩)
      exact ⟨z, (List.mem_erase_of_ne distinct).mpr hz, slot, tz, upper⟩
    have bound := ih tail rest
    have remain := erase_value ho
    change c.atoms + value cs ≤ value origin
    omega

/-- An ideal witness for the two necessary accounting conditions.
No optimizer, order of searches, interval approximation or running-time
bound is assumed. The witness is private mathematical data. -/
def Funded (rows : List (List Coin)) :=
  ∃ paid, Fits rows paid ∧ paid.Nodup ∧
  ∀ sub : List Coin, sub.Sublist paid →
    ∀ origin, (∀ c ∈ sub, Draws c origin) → value sub ≤ value origin

theorem funding_witness {ps} (bound : Bound ps) (once : (stamps ps).Nodup) :
    Funded (ps.map Pick.row) := by
  refine ⟨selected ps, picks_fit bound, no_double_debit bound once, ?_⟩
  rw [markers_agree bound] at once
  intro sub incl origin sources
  exact origin_bound (once.sublist (incl.map Coin.tag)) sources

/-- In particular, descendants of one payment plus the fee paid there
cannot demand more than that payment received. -/
theorem payment_budget {prior now p cs} (bal : Balanced prior now p)
    (once : (cs.map Coin.tag).Nodup) (src : ∀ c ∈ cs, Draws c p.outputs) :
    value cs + p.fee ≤ p.inOld + p.inNow := by
  rw [bal.payment]
  exact Nat.add_le_add_right (origin_bound once src) _

inductive WithFunding (q : Nat) : List (Block × Nat) → State → Prop
  | start : WithFunding q [] initial
  | extend {xs s b e} : WithFunding q xs s → Accepted q s b e →
      Funded ((candidateRows xs b).map Pick.row) →
      WithFunding q (xs ++ [(b,e)]) (advance s b)

theorem funding_gate_iff {q xs s} (hq : 2^254 ≤ q) :
    WithFunding q xs s ↔ Run q unrestricted initial xs s := by
  constructor
  · intro run
    induction run with
    | start => exact .start _
    | extend _ h _ ih => exact .extend ih h trivial
  · intro run
    induction run with
    | start => exact .start
    | extend prev h _ ih =>
      obtain ⟨links, once⟩ := whole_window hq prev h
      exact .extend ih h (funding_witness links once)

namespace Examples

def splitRows := [[child 0 8250], [child 1 8249]]

def canPay (left right : Nat) :=
  ∃ a b : Nat, a + b ≤ 16499 ∧ left ≤ a ∧ right ≤ b

/-- Two downstream singleton references are distinct. Matching succeeds,
but amounts demanded by the children can still exceed their common origin
when the per-payment amount relation has been discarded. -/
theorem independent_flow_rejection :
    Feasible splitRows ∧ canPay 8249 8248 ∧ canPay 8249 0 ∧ canPay 0 8251 ∧
    ¬canPay 8249 8251 := by
  refine ⟨⟨[child 0 8250, child 1 8249],
    .cons (by simp) (.cons (by simp) .nil), by decide⟩, ⟨8250,8249,by decide⟩,
    ⟨8250,8249,by decide⟩, ⟨8248,8251,by decide⟩, ?_⟩
  rintro ⟨a,b,sum,left,right⟩
  omega

end Examples
end Xad
