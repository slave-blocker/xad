import Xad.Lanes

/-! Composition from interpreted verifier equations to conservation.
Evidence lists the arithmetic obligations separately for each payment
shape. The ordered public records and the meaning of decoded coordinates
are inputs to this model. -/
namespace Xad
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

def locked (c : Coin) : Pick := ⟨[c], c, .lock c.slot⟩

/-- Only monetary checks are represented. Any other validation rule may
exclude extra candidates. A renewal list models a solo renewal or ferry. -/
inductive Evidence (m : Encoding F q) (old now : List Coin) : Payment → Prop
  | single {r : RingData F} {outs coords fee burn l x} :
      CheckedRing m now r → Current r → CreditCheck m outs coords →
      outs.length ≤ 2 → fee ≤ capacity →
      DeltaRows r.v m.direction l x (r.delta (creditTotal m coords fee outs)) →
      Evidence m old now ⟨[], [r.chosen m], outs, 0, fee, burn⟩
  | pair {r s : RingData F} {outs coords fee burn l x} :
      CheckedRing m now r → CheckedRing m now s → Current r → Current s →
      CreditCheck m outs coords → outs.length ≤ 2 → fee ≤ capacity →
      r.v.header.b = s.v.header.b →
      JointDelta r.v s.v m.direction l x (r.delta (feePoint m 0))
        (s.delta (creditTotal m coords fee outs)) →
      Evidence m old now ⟨[], [r.chosen m, s.chosen m], outs, 0, fee, burn⟩
  | swap {c : Coin} {out coords fee u multiplier pad} :
      c ∈ now → c.tag = .lock c.slot → c.atoms ≤ capacity → fee ≤ capacity →
      CreditCheck m [out] coords → Represents m.direction u (m.ofNat c.atoms) →
      multiplier ≠ 0 →
      multiplier * (u.x - (creditTotal m coords fee [out]).x) = m.direction.x * pad →
      multiplier * (u.y - (creditTotal m coords fee [out]).y) = m.direction.y * pad →
      Evidence m old now ⟨[], [locked c], [out], 0, fee, 0⟩
  | renewal {lanes : List (Lane F)} {coords moved mask} :
      (∀ a ∈ lanes, CheckedLane m old coords a) →
      (lanes.length = 1 ∨ lanes.length = 64) →
      total Lane.fee lanes ≤ capacity → moved ≤ capacity →
      creditTotal m coords (total Lane.fee lanes) (lanes.map Lane.out) =
        ⟨m.direction.x * mask, m.ofNat moved + m.direction.y * mask⟩ →
      Evidence m old now ⟨debits m lanes, [], lanes.map Lane.out, moved, total Lane.fee lanes, 0⟩

theorem input_facts {ps : List Pick} {stock}
    (h : ∀ p ∈ ps, Debitable stock p) :
    Bound ps ∧ selected ps ⊆ stock ∧ (∀ c ∈ selected ps, c.atoms ≤ capacity) := by
  refine ⟨fun p hp => (h p hp).linked, ?_, ?_⟩
  · intro c hc
    obtain ⟨p, hp, rfl⟩ := List.mem_map.mp hc
    exact (h p hp).member
  · intro c hc
    obtain ⟨p, hp, rfl⟩ := List.mem_map.mp hc
    exact (h p hp).amount

theorem current_facts {old now} {ps : List Pick} {outs coords} {fee burn : Nat}
    (used : ∀ p ∈ ps, Debitable now p)
    (credits : CreditCheck m outs coords) (inputs : ps.length ≤ 2)
    (outputs : outs.length ≤ 2) (fees : fee ≤ capacity)
    (same : value (selected ps) % q = (value outs + fee) % q) :
    Local q old now ⟨[], ps, outs, 0, fee, burn⟩ := by
  obtain ⟨bound, lookup, range⟩ := input_facts used
  refine ⟨by simp [Bound], bound, by simp [selected], lookup, by simp [selected], range,
    fun c hc => credit_cap (credits.ranges c hc), ?_, ?_, fees, Nat.zero_le _, rfl, ?_⟩
  · simp only [List.length_nil, Nat.zero_add]; omega
  · exact Nat.le_trans outputs (by decide)
  · simpa only [Payment.inOld, Payment.inNow, Payment.credit, value, selected,
      List.map_nil, total_nil, Nat.zero_add] using same

theorem evidence_local {old now p} (hq : 2^254 ≤ q) (h : Evidence m old now p) :
    Local q old now p := by
  cases h with
  | single ring current credits n fee eq =>
    have link := read_candidate ring
    have same := single_projection ring (target_value credits _) eq
    rw [current _ (one_hot ring.selector).1] at same
    apply current_facts _ credits (by simp) n fee
    · simpa only [value, selected, RingData.chosen, RingData.record, List.map_cons,
        List.map_nil, total_cons, total_nil, Nat.add_zero] using same
    · intro p hp
      rw [List.mem_singleton.mp hp]
      exact link
  | pair first second ca cb credits n fee shared eq =>
    have empty : Represents m.direction (feePoint m 0) (m.ofNat 0) := by
      simp only [Represents, Coordinates.proj, projection, feePoint, mul_zero, sub_zero]
    have same := paired_projection first second ca cb empty (target_value credits _) shared eq
    apply current_facts _ credits (by simp) n fee
    · simpa only [value, selected, RingData.chosen, RingData.record, List.map_cons,
        List.map_nil, total_cons, total_nil, Nat.add_zero] using same
    · intro p hp
      rcases List.mem_cons.mp hp with rfl | tail
      · exact read_candidate first
      · rw [List.mem_singleton.mp tail]
        exact read_candidate second
  | swap issued tag amount fee credits source nz first second =>
    have same := lock_amount m.nonzero nz source (target_value credits _) first second
    apply current_facts _ credits (by simp) (by simp) fee
    · simpa only [value, selected, locked, List.map_cons, List.map_nil, total_cons,
        total_nil, Nat.add_zero] using m.modulus same
    · intro p hp
      rw [List.mem_singleton.mp hp]
      exact ⟨issued, ⟨by simp [locked], tag.symm⟩, amount⟩
  | @renewal lanes coords moved mask rows count fees cap check =>
    obtain ⟨links, lookup, range⟩ := input_facts (lane_inputs rows)
    have credits := lane_outputs rows
    have payment := lane_sum hq rows
    have aggregate := aggregate_value credits check
    have size : lanes.length ≤ 64 := by omega
    refine ⟨links, by simp [Bound], lookup, by simp [selected], range, by simp [selected],
      fun c hc => credit_cap (credits.ranges c hc), ?_, ?_, fees, cap, ?_, ?_⟩
    · simpa [debits] using size
    · simpa using size
    · change value (selected (debits m lanes)) % q = moved % q
      rw [payment]
      exact aggregate
    · change (value (selected (debits m lanes)) + 0) % q = _
      rw [Nat.add_zero, payment]
      rfl

/-- A decoded block supplies no assignment or flow certificate. -/
structure Verified (m : Encoding F q) (s : State) (b : Block) (earned : Nat) : Prop where
  publicCheck : Monetary s.pools b.master earned
  checks : ∀ p ∈ b.payments, Evidence m s.prior.issued s.current.issued p
  distinct : b.tags.Nodup
  fresh : ∀ t ∈ b.tags, t ∉ s.marks
  moved : b.master.moved = b.batch.moved
  fees : b.master.fees = b.batch.fee
  burn : b.master.burn = b.batch.burn
  payout : value b.rewards + b.master.burn = b.master.issue + b.master.fees

theorem verified_accepted {s b e} (hq : 2^254 ≤ q) (h : Verified m s b e) :
    Accepted q s b e :=
  ⟨h.publicCheck, fun p hp => evidence_local hq (h.checks p hp),
    h.distinct, h.fresh, h.moved, h.fees, h.burn, h.payout⟩

inductive VerifiedRun (m : Encoding F q) : List (Block × Nat) → State → Prop
  | start : VerifiedRun m [] initial
  | extend {xs s b e} : VerifiedRun m xs s → Verified m s b e →
      VerifiedRun m (xs ++ [(b,e)]) (advance s b)

theorem to_run {xs t} (hq : 2^254 ≤ q) (run : VerifiedRun m xs t) :
    Run q unrestricted initial xs t := by
  induction run with
  | start => exact .start _
  | extend _ hm ih => exact .extend ih (verified_accepted hq hm) trivial

theorem from_rows_to_stock {xs t} (hq : 2^254 ≤ q) (run : VerifiedRun m xs t) :
    Matched q xs t ∧ t.outstanding ≤ t.pools.stock ∧ t.pools.stock ≤ capacity ∧
    ∃ issued removed, PublicRun genesis (xs.map (fun entry => (entry.1.master, entry.2)))
      t.pools issued removed ∧ issued = t.pools.stock + removed :=
  end_to_end hq (to_run hq run)

end Xad
