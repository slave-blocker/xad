import Xad.Verification

/-! A serial is an interval of atom positions. Endpoints are mathematical
integers. A position is private, ephemeral, and scoped by strand and event. -/
namespace OrdinalSerial
open Xad

structure Span where
  start : Nat
  width : Nat
  deriving DecidableEq, Repr

def Span.finish (s : Span) := s.start + s.width
def Span.has (s : Span) (i : Nat) := s.start ≤ i ∧ i < s.finish

/-- Concatenation at a split, merge or fee boundary. -/
theorem partition (start a b i : Nat) :
    (Span.mk start (a+b)).has i ↔
      (Span.mk start a).has i ∨ (Span.mk (start+a) b).has i := by
  simp only [Span.has, Span.finish]
  omega

theorem separate (start a b i : Nat) :
    ¬ ((Span.mk start a).has i ∧ (Span.mk (start+a) b).has i) := by
  simp only [Span.has, Span.finish]
  omega

/-- Which output slot and local atom carry this rank? Equal widths are
different occurrences. A zero width owns no rank. -/
inductive At : List Nat → Nat → Nat → Nat → Prop
  | first {w rest i} : i < w → At (w :: rest) i 0 i
  | skip {w rest i slot j} : At rest i slot j → At (w :: rest) (w+i) (slot+1) j

theorem at_bound {ws rank slot j} (h : At ws rank slot j) :
    rank < total id ws := by
  induction h with
  | first lt => simp only [total_cons, id_eq]; omega
  | skip _ ih => simp only [total_cons, id_eq]; omega

theorem locate {ws : List Nat} {rank} (h : rank < total id ws) :
    ∃ slot j, At ws rank slot j := by
  induction ws generalizing rank with
  | nil => simp at h
  | cons w rest ih =>
    by_cases small : rank < w
    · exact ⟨0, rank, .first small⟩
    simp only [total_cons, id_eq] at h
    obtain ⟨s,j,ok⟩ := ih (rank := rank - w) (by omega)
    have step := At.skip (w := w) ok
    rw [Nat.add_sub_of_le (Nat.le_of_not_lt small)] at step
    exact ⟨s+1,j,step⟩

theorem single_owner {ws i s a t b} (left : At ws i s a) (right : At ws i t b) :
    s = t ∧ a = b := by
  induction left generalizing t b with
  | first lt =>
    cases right with
    | first => exact ⟨rfl,rfl⟩
    | skip => omega
  | skip prior ih =>
    rename_i w rest k slot j
    generalize he : w + k = r at right
    cases right with
    | first => omega
    | skip next =>
      have eq := Nat.add_left_cancel he
      subst k
      obtain ⟨rfl,rfl⟩ := ih next
      exact ⟨rfl,rfl⟩

theorem one_rank {ws i k s a} (left : At ws i s a) (right : At ws k s a) : i = k := by
  induction left generalizing k with
  | first => cases right; rfl
  | skip _ ih =>
    cases right with
    | skip next => rw [ih next]

/-- Every destination atom has exactly one source position. Transport
backwards uses the same rank. No list of atoms need ever be stored. -/
theorem transport {src dst : List Nat} (eq : total id src = total id dst)
    {i slot j} (here : At dst i slot j) :
    ∃ s a, At src i s a ∧
      ∀ k t b, At dst k slot j → At src k t b → k = i ∧ s = t ∧ a = b := by
  obtain ⟨s, a, pick⟩ := locate (ws := src) (rank := i) (eq.symm ▸ at_bound here)
  refine ⟨s,a,pick,?_⟩
  intro k t b there next
  have same := one_rank there here
  subst k
  exact ⟨rfl,single_owner pick next⟩

theorem widths (coins : List Coin) : total id (coins.map Coin.atoms) = value coins :=
  total_map id Coin.atoms coins

theorem payment_ranks {old now p} (ok : Balanced old now p) :
    total id (((selected p.old) ++ (selected p.current)).map Coin.atoms) =
    total id (p.outputs.map Coin.atoms ++ [p.fee]) := by
  rw [widths, total_append, widths]
  simpa [Payment.inOld, Payment.inNow, Payment.credit, value] using ok.payment

/-- A haircut retains an initial subinterval per live receipt. -/
theorem cut_subset (gross w : Nat) : cutAmount gross w ≤ w := by
  unfold cutAmount
  split
  · exact Nat.le_refl _
  · rename_i h
    have le := Nat.mul_le_mul_left w (Nat.le_of_not_le h)
    have bound := Nat.le_trans (Nat.div_mul_le_self _ gross) le
    rw [Nat.mul_comm _ gross, Nat.mul_comm w gross] at bound
    exact Nat.le_of_mul_le_mul_left bound (by omega)

end OrdinalSerial
