import Policy
import Necessity
import Xad.Observation

namespace Independent.Examples
open Xad

def reward (height award : Nat) : Body :=
  ⟨height, award, [], [⟨height, .serial height, subsidy height + award⟩]⟩

variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1]
variable {q : Nat} (m : Encoding F q)

theorem reward_ok {s : Book} {n a : Nat} (tip : s.tip = n) (early : n < period)
    (award : a = 0 ∨ a = maxProver) : Admit m s (reward (n+1) a) a := by
  refine ⟨?_, rfl, ?_, by simp [reward], ?_, ?_, ?_⟩
  · rw [tip, nextHeight, if_neg (by omega)]
    rfl
  · change a = 0 ∨ 20 ≤ a ∧ a ≤ maxProver
    rcases award with rfl | rfl <;> decide
  · simp [reward, Body.tags, Body.batch, collect, emptyPayment, stamps]
  · simp [reward, Body.tags, Body.batch, collect, emptyPayment, stamps]
  · simp [reward, Body.batch, collect, emptyPayment, Body.issue, value]

theorem early_steps [Scalar.Laws F] (hq : 2^254 ≤ q) {n : Nat} (early : n < period) :
    ∃ xs s, Path m start xs s 0 ∧ s.tip = n ∧ s.live = n * (264000 + maxProver) := by
  induction n with
  | zero => exact ⟨[], start, .nil, rfl, rfl⟩
  | succ n ih =>
    obtain ⟨xs, s, path, tip, live⟩ := ih (by omega)
    let b := reward (n+1) maxProver
    have ok : Admit m s b maxProver := reward_ok m tip (by omega) (.inr rfl)
    have mid : ¬b.seal := by
      change (n+1) % period ≠ 0
      rw [Nat.mod_eq_of_lt early]
      omega
    let x : Entry := ⟨b,maxProver,0⟩
    have loss : x.lost s = 0 := by
      simp only [x, Entry.lost, expires, haircut, if_neg mid]
      rfl
    have more := Path.snoc (x := x) path ok
    rw [loss] at more
    refine ⟨_, _, more, ?_, ?_⟩
    · change (step s b 0).tip = _
      rw [step, if_neg mid]
      rfl
    · have rate : b.issue = 264000 + maxProver := by
        simp [Body.issue, b, reward, subsidy, show n+1 ≤ 2*period by omega]
      have eq := exact_step hq (conservation hq start_covered path).1 ok 0
      rw [rate, expires, haircut, if_neg mid, if_neg mid] at eq
      have burn : b.batch.burn = 0 := rfl
      change (step s b 0).live = _
      rw [Nat.succ_mul, ← live]
      omega

/-- Hypothetical external entitlements, not claims about checkpoint coverage.
The numeric per-award limit alone does not imply the simultaneous cap. -/
theorem cap_can_fail [Scalar.Laws F] (hq : 2^254 ≤ q) : ∃ xs s, Path m start xs s 0 ∧ capacity < s.live := by
  obtain ⟨xs, s, ok, _, amount⟩ := early_steps m hq (n := 10000) (by decide)
  exact ⟨xs, s, ok, by rw [amount]; decide⟩

def initialRoom := capacity - 2 * period * 264000

theorem short_prefix {n a : Nat} (early : n < period) (award : a = 0 ∨ a = maxProver)
    (fits : n * a ≤ initialRoom) :
    ∃ xs w s, Reduced m xs w s ∧ w.tip = n ∧ s.tip = n ∧
      w.read.stock = n * (264000 + a) := by
  induction n with
  | zero => exact ⟨[], empty, start, .nil, rfl, rfl, by simp [empty, Window.read, Pools.stock, net]⟩
  | succ n ih =>
    rw [Nat.succ_mul] at fits
    obtain ⟨xs, w, s, prev, tip, sync, stock⟩ := ih (by omega) (by omega)
    let b := reward (n+1) a
    have ok : Admit m s b a := reward_ok m sync (by omega) award
    have reg : Registered b := by simp [Registered, b, reward]
    have room : Room w.read b.prover := by
      change w.read.stock + miningReserve w.tip + a ≤ capacity
      rw [stock, tip, miningReserve, if_pos (by omega), Nat.mul_add]
      unfold initialRoom capacity period at *
      omega
    have mid : (n+1) % period ≠ 0 := by rw [Nat.mod_eq_of_lt early]; omega
    have rate : subsidy (n+1) = 264000 := by simp [subsidy, show n+1 ≤ 2*period by omega]
    refine ⟨_, _, _, .snoc prev ok reg room, ?_, ?_, ?_⟩
    · simp [push, Body.flow, b, reward, mid]
    · simp [step, Body.seal, b, reward, mid]
    · rw [read_push, Nat.succ_mul, ← stock]
      simp [finish, Master.seal, expand, Flow.credit, Body.flow, b, reward, Body.batch,
        collect, emptyPayment, mid, rate, Pools.stock, Nat.add_assoc]

theorem history_matters :
    ∃ xs ys w v s t b,
      Reduced m xs w s ∧ Reduced m ys v t ∧ s.tip = t.tip ∧
      Admit m s b maxProver ∧ Admit m t b maxProver ∧
      Room w.read b.prover ∧ ¬Room v.read b.prover := by
  obtain ⟨xs, w, s, low, wt, st, ws⟩ :=
    short_prefix m (n:=102) (a:=0) (by decide) (.inl rfl) (by decide)
  obtain ⟨ys, v, t, high, vt, tt, vs⟩ :=
    short_prefix m (n:=102) (a:=maxProver) (by decide) (.inr rfl) (by decide)
  refine ⟨xs, ys, w, v, s, t, reward 103 maxProver, low, high, st.trans tt.symm,
    reward_ok m st (by decide) (.inr rfl), reward_ok m tt (by decide) (.inr rfl), ?_⟩
  change w.read.stock + miningReserve w.tip + maxProver ≤ capacity ∧
    ¬v.read.stock + miningReserve v.tip + maxProver ≤ capacity
  rw [wt, vt, ws, vs]
  decide

/-- Two valid public parents, equal height and stock, identical next flow.
The sealed balances agree even though expiry, reduction and pricing differ. -/
def parent (extra : Nat) : Pools :=
  ⟨3 * period - 1, 1000000 - extra, retainedLimit - 6000 + extra⟩

def closing : Flow := ⟨3 * period, 0, 0, 0, 0⟩
def lastMaster (extra : Nat) := expand (parent extra) closing

theorem same_stock :
    (parent 0).valid ∧ (parent 1).valid ∧ (parent 0).stock = (parent 1).stock ∧
    Audit (parent 0) closing 0 ∧ Audit (parent 1) closing 0 ∧
    finish (parent 0) (lastMaster 0) = finish (parent 1) (lastMaster 1) ∧
    expiry (parent 0) (lastMaster 0) = 1000000 ∧ expiry (parent 1) (lastMaster 1) = 999999 ∧
    reduction (lastMaster 0) = 0 ∧ reduction (lastMaster 1) = 1 ∧
    cutAmount (lastMaster 0).created 16500 = 16500 ∧
    cutAmount (lastMaster 1).created 16500 = 16499 := by
  unfold Pools.valid
  decide

theorem no_stock_only_pricing :
    ¬∃ price : Nat → Nat → Flow → Nat → Nat, ∀ (p : Pools) (f : Flow) (a : Nat),
      p.valid → Audit p f 0 → price p.tip p.stock f a = cutAmount (expand p f).created a := by
  rintro ⟨price, h⟩
  obtain ⟨v0,v1,eq,h0,h1,_,_,_,_,_,c0,c1⟩ := same_stock
  have x := (h _ _ 16500 v0 h0).trans c0
  have y := (h _ _ 16500 v1 h1).trans c1
  rw [eq] at x
  exact (by decide : (16500:Nat) ≠ 16499) (x.symm.trans y)

/-- Same backing, different sum of individual floor quotients. -/
theorem rounding_gap :
    let g := retainedLimit + 1
    cutAmount g g = retainedLimit ∧
    cutAmount g 16500 + cutAmount g (g - 16500) = retainedLimit - 1 := by decide

/-- If the retained audit log omits migration, identical remaining
fields can lead to different public stock after expiry. -/
def renew : Flow := { closing with moved := 16500 }
def omitMigration (f : Flow) := (f.height, f.prover, f.fees, f.burn)

theorem migration_matters :
    let p : Pools := ⟨3 * period - 1, 2000000000, 2100000000⟩
    p.valid ∧ Audit p closing 0 ∧ Audit p renew 0 ∧
    omitMigration closing = omitMigration renew ∧
    (finish p (expand p closing)).stock + 16500 = (finish p (expand p renew)).stock := by
  dsimp only
  unfold Pools.valid
  decide

open Xad.Examples

/-- Neither a public delta nor the reconstructed master certifies the
hidden amount in the absence of the private payment equations. -/
theorem hidden_excess :
    (strip (blockFor leftOK)).flow = (strip (blockFor extra)).flow ∧
    Audit before61 (strip (blockFor extra)).flow 0 ∧
    resources extra = resources leftOK + 1 ∧ ¬extra.balanced := by
  obtain ⟨ok, _, _, good, _, bad⟩ := one_atom
  have audit := ((audit_iff _ _ _).mp ok).1
  exact ⟨rfl, audit, by rw [good, bad], both_possible.2.2.1⟩

theorem serial_link_matters :
    Audit before62 (project proposal62) 0 ∧ (stamps (picks 17)).Nodup ∧
    ¬Feasible (rows 17) ∧ ¬Bound (picks 17) :=
  ⟨((audit_iff _ _ _).mp independent_rejection.1).1, independent_rejection.2⟩

/-- A nonempty accepted monetary prefix, quantified over the encoding. -/
theorem first_receipt [Scalar.Laws F] (hq : 2^254 ≤ q) (basis : Basis) :
    ∃ t s, ByEvents m basis [(reward 1 0, 0)] t s ∧
      splitStock 264000 t.recent = (0, 264000) ∧ t.read.stock = 264000 := by
  have ok : Admit m start (reward 1 0) 0 :=
    reward_ok m (n := 0) rfl (by decide) (.inl rfl)
  have prev : Reduced m [(reward 1 0, 0)] (push empty (reward 1 0).flow)
      (step start (reward 1 0) (scale empty (reward 1 0))) :=
    .snoc .nil ok (by simp [Registered, reward]) (by unfold Room; decide)
  refine ⟨_, _, to_events hq prev basis, ?_⟩
  cases basis <;> decide

/-- Arithmetic fixture. A burn exceeding this step's issuance is
charged against existing current credits. Saturating each block separately
overstates the closing balance by ignoring the excess burn. -/
theorem burn_across_blocks :
    let a : List Delta := [⟨6000, 0, 7000⟩, ⟨6000, 16500, 0⟩]
    let r : List Delta := [⟨6005, 0, 7005⟩, ⟨6010, 16500, 10⟩]
    grossOf a = 21500 ∧ grossOf r = 21500 ∧
    splitStock 25000 a = (3500,21500) ∧
    grossOf a ≠ grossOf (a.take 1) + grossOf a.tail := by decide

/-- Forgetting the expired period cannot change the denominator or
the post-seal reading. The retained gross exceeds the cap on carry by one. -/
theorem prune_and_price :
    let t : Tape := ⟨3 * period - 1, [⟨1000000,0,0⟩], [⟨retainedLimit - 6000,0,0⟩]⟩
    let close := fun w => recordDelta w (3 * period) ⟨6000,1,0⟩
    close t = close { t with closed := [] } ∧
    (close t).read = ⟨3 * period, retainedLimit, 0⟩ ∧
    cutAmount (grossOf (close t).closed) 16500 = 16499 ∧
    splitStock retainedLimit (close t).recent = (retainedLimit,0) := by decide

end Independent.Examples
