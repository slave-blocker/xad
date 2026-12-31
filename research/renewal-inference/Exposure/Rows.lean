import Exposure.Amounts

/-! Connect the public ring slots to each privately consumed record.
The premise comes directly from the checked payment equations. -/
namespace Renewal.Exposure
open Xad Xad.Scalar
open OrdinalSerial (Frame exact_lane)

inductive Reads (t : Table) : List RenewalInput → List Coin → Prop
  | nil : Reads t [] []
  | cons {a : RenewalInput} {c : Coin} {ps cs} :
      c.slot ∈ a.ring → (a.gross t).Has c.atoms → Reads t ps cs →
      Reads t (a :: ps) (c :: cs)

theorem Reads.append {t ps qs cs ds} (h : Reads t ps cs) (g : Reads t qs ds) :
    Reads t (ps ++ qs) (cs ++ ds) := by
  induction h with
  | nil => exact g
  | cons mem bound _ ih => exact .cons mem bound ih

section
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q} {t : Table} {old now : List Coin}

theorem lane_reads {lanes : List (Lane F)} {offer coords} (hq : 2^254 ≤ q)
    (align : Aligned t old) (ok : ∀ a ∈ lanes, Pricing m old coords a offer) :
    Reads t (lanes.map (renewalInput m offer)) (selected (debits m lanes)) := by
  induction lanes with
  | nil => exact .nil
  | cons a xs ih =>
    have price := ok a (by simp)
    have inside := renewalInput_price hq align price
    rw [← exact_lane hq price.lane] at inside
    have mem := (read_candidate price.lane.ring).linked.1
    exact .cons (List.mem_map.mpr ⟨_,mem,rfl⟩) inside
      (ih (fun z hz => ok z (by simp [hz])))

theorem row_reads {p u a} (hq : 2^254 ≤ q) (align : Aligned t old)
    (one : Render m old now p u a) :
    Reads t (members [a]) (selected p.old) := by
  cases one with
  | standard _ no _ => rw [no]; exact .nil
  | cross prices _ _ =>
    simp only [members,List.append_nil]
    exact lane_reads hq align prices

theorem reads {ps u ss} (hq : 2^254 ≤ q) (align : Aligned t old)
    (showing : ShowAll m old now ps u ss) :
    Reads t (members ss) (selected (collect ps).old) := by
  induction showing with
  | nil => exact .nil
  | @cons p u a ps _ xs one _ ih =>
    have take := (row_reads hq align one).append ih
    rw [show members (a::xs) = members [a] ++ members xs by cases a <;> simp [members]]
    simp only [collect,join,selected,List.map_append]
    exact take
end

def touched (xs : List RenewalInput) : Flags :=
  fun i => xs.any fun a => a.ring.contains i

theorem marked {a : RenewalInput} {n xs} (mem : n ∈ a.ring) :
    touched (a :: xs) n = true := by simp [touched,mem]

def upper (p : Nat) (t : Table) (a : RenewalInput) := min p (a.gross t).hi
def lower (p : Nat) (t : Table) (a : RenewalInput) := max p (a.gross t).lo

/-- Each real source is charged against its own public ring, plus the
unused reserve for that source. Other slots remain available. -/
theorem charges {t ps cs} (seen : Reads t ps cs) (p : Nat) (a : Flags)
    (marks : ∀ i, touched ps i = true → a i = true) :
    value cs ≤ total (upper p t) ps + total (held (credit p) a) cs ∧
    total (lower p t) ps ≤ value cs + total (held (deficit p) a) cs := by
  induction seen with
  | nil => exact ⟨Nat.le_refl _,Nat.le_refl _⟩
  | @cons row c ps cs mem bound _ ih =>
    have one := marks _ (marked mem)
    have rest := ih (fun i hi => marks i (by simp [touched] at hi ⊢; exact Or.inr hi))
    simp only [total_cons,value,upper,lower,held,credit,deficit] at rest ⊢
    rw [if_pos one,if_pos one]
    unfold Range.Has at bound
    omega

end Renewal.Exposure
