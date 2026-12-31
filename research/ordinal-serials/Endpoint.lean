import Compact

/-! No solo or ferry gross opening in the proposed admission rule. The
endpoint moves by exactly the checked lane targets, including their fees. -/
namespace OrdinalSerial
open Xad Xad.Scalar Xad.Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

def zeroEnd (m : Encoding F q) := feePoint m 0

theorem zero_rep (m : Encoding F q) :
    Represents m.direction (zeroEnd m) (m.ofNat 0) := by
  simp only [zeroEnd, feePoint, Represents, Coordinates.proj, projection, mul_zero, sub_zero]

theorem extend_end {u v x y}
    (hu : Represents m.direction u (m.ofNat x)) (hv : Represents m.direction v (m.ofNat y)) :
    Represents m.direction (u.plus v) (m.ofNat (x+y)) := by
  rw [m.plus]
  exact rep_sum hu hv

/-- All amount and source fields of Payment are interpreted witnesses.
Current covers the existing one/two-input and swap cases only. The new
constructor needs neither an aggregate proof nor a migration parameter. -/
inductive Piece (m : Encoding F q) (old now : List Coin) : Payment → Coordinates F → Prop
  | current {p} : Evidence m old now p → p.old = [] → p.burn ≤ p.fee →
      Piece m old now p (zeroEnd m)
  | cross {lanes : List (Lane F)} {coords} :
      (∀ a ∈ lanes, RenewalLane m old coords a) →
      (lanes.length = 1 ∨ lanes.length = 64) → total Lane.fee lanes ≤ capacity →
      Piece m old now
        ⟨debits m lanes, [], lanes.map Lane.out,
          value (lanes.map Lane.out) + total Lane.fee lanes, total Lane.fee lanes, 0⟩
        (creditTotal m coords (total Lane.fee lanes) (lanes.map Lane.out))

structure Facts (m : Encoding F q) (old now : List Coin) (p : Payment)
    (u : Coordinates F) : Prop where
  balanced : Balanced old now p
  priced : Represents m.direction u (m.ofNat p.moved)
  fee : p.burn ≤ p.fee
  funded : p.burn ≤ p.inNow

theorem piece_facts {old now p u} (hq : 2^254 ≤ q) (piece : Piece m old now p u) :
    Facts m old now p u ∧ (p.moved ≤ capacity → Local q old now p) := by
  cases piece with
  | current proof noOld burn =>
    have loc := evidence_local hq proof
    have bal := local_balance hq loc
    have empty : p.inOld = 0 := by simp [Payment.inOld, noOld, selected, value]
    have nil := empty.symm.trans bal.migration
    have pay := bal.payment
    exact ⟨⟨bal, nil ▸ zero_rep m, burn, by omega⟩, fun _ => loc⟩
  | @cross lanes coords rows count fees =>
    have inputs : ∀ p ∈ debits m lanes, Debitable old p := by
      intro p hp
      obtain ⟨a,ha,rfl⟩ := List.mem_map.mp hp
      exact read_candidate (rows a ha).ring
    obtain ⟨links,lookup,range⟩ := input_facts inputs
    have capOut : ∀ c ∈ lanes.map Lane.out, c.atoms ≤ capacity := by
      intro c hc
      obtain ⟨a,ha,rfl⟩ := List.mem_map.mp hc
      exact (rows a ha).receipt.cap
    have paid := renewal_sum hq rows
    have size : lanes.length ≤ 64 := by omega
    constructor
    · refine ⟨⟨links, by simp [Bound], lookup, by simp [selected], paid, ?_⟩,
        renewal_target_sum rows _, Nat.zero_le _, Nat.zero_le _⟩
      exact (Nat.add_zero _).trans paid
    · intro cap
      refine ⟨links, by simp [Bound], lookup, by simp [selected], range, by simp [selected],
        capOut, ?_, ?_, fees, cap, ?_, ?_⟩
      · simpa [debits] using size
      · simpa using size
      · exact congrArg (· % q) paid
      · exact congrArg (· % q) ((Nat.add_zero _).trans paid)

/-- Canonical order. A batch advances the cursor once by its complete
set of target bindings. The inside of a batch can also be scanned. -/
inductive Scan (m : Encoding F q) (old now : List Coin) : List Payment → Coordinates F → Prop
  | nil : Scan m old now [] (zeroEnd m)
  | cons {p u ps v} : Piece m old now p u → Scan m old now ps v →
      Scan m old now (p :: ps) (u.plus v)

theorem scan_facts {old now ps u} (hq : 2^254 ≤ q) (scan : Scan m old now ps u) :
    Facts m old now (collect ps) u ∧
    ((collect ps).moved ≤ capacity → ∀ p ∈ ps, Local q old now p) := by
  induction scan with
  | nil =>
    refine ⟨⟨block_balance hq (by simp), zero_rep m, Nat.le_refl _, Nat.le_refl _⟩,
      by simp⟩
  | @cons p u ps v piece _ ih =>
    obtain ⟨a, al⟩ := piece_facts hq piece
    obtain ⟨b, bl⟩ := ih
    refine ⟨⟨balance_join a.balanced b.balanced, extend_end a.priced b.priced,
      Nat.add_le_add a.fee b.fee, ?_⟩, ?_⟩
    · simpa only [collect, join, Payment.inNow, selected, value, List.map_append,
        total_append] using Nat.add_le_add a.funded b.funded
    · intro bound t ht
      change p.moved + (collect ps).moved ≤ capacity at bound
      rcases List.mem_cons.mp ht with eq | tail
      · exact eq ▸ al (by omega)
      · exact bl (by omega) t tail

/-- A sender supplies a range proof on the target shifted down by lo.
Exact amounts are possible via a directly checked opening. Each sender
works independently. Sums are formed by the verifier. -/
inductive Cover (m : Encoding F q) : Coordinates F → Nat → Nat → Prop
  | exactValue (n : Nat) (r : F) :
      Cover m ⟨m.direction.x * r,m.ofNat n + m.direction.y * r⟩ n n
  | hidden {u : Coordinates F} {lo width : Nat} :
      Digits.Equations m (u.minus (feePoint m lo)) width → Cover m u lo (lo+width)
  | uniform {u : Coordinates F} {lo hi : Nat} :
      lo ≤ hi → hi ≤ capacity →
      Digits.Equations m (u.minus (feePoint m lo)) (capacity-1) →
      Digits.Equations m ((feePoint m hi).minus u) (capacity-1) → Cover m u lo hi
  | empty : Cover m (zeroEnd m) 0 0
  | append {x y a b c d} : Cover m x a b → Cover m y c d →
      Cover m (x.plus y) (a+c) (b+d)

/-- The same proof certifies the positive receipt and its renewal
interval. The fee cancels from the lower endpoint. -/
theorem one_proof {u : Coordinates F} {width fee : Nat} (hq : 2^254 ≤ q) (lim : width ≤ capacity-1)
    (cert : Digits.Equations m (u.minus (feePoint m 1)) width) (slot : Nat) (tag : Tag) :
    (∃ n, Certified m u ⟨slot,tag,n⟩ ∧ n ≤ width+1) ∧
    Cover m (u.plus (feePoint m fee)) (fee+1) (fee+1+width) := by
  refine ⟨smaller_range hq lim cert slot tag, Cover.hidden ?_⟩
  have eq : (u.plus (feePoint m fee)).minus (feePoint m (fee+1)) =
      u.minus (feePoint m 1) := by
    simp only [Coordinates.plus,Coordinates.minus,feePoint,m.plus,add_zero]
    rw [add_comm u.y,common_pad]
  rw [eq]
  exact cert

theorem shifted {u n} (cert : Digits.Equations m (u.minus (feePoint m n)) (capacity-1)) :
    ∃ k, k ≤ capacity-1 ∧ Represents m.direction u (m.ofNat (k+n)) := by
  obtain ⟨k,digits,rep⟩ := Digits.normalized_value cert
  have fee : Represents m.direction (feePoint m n) (m.ofNat n) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
  have sum := extend_end rep fee
  unfold Represents at *
  rw [projection_add,projection_sub,sub_add] at sum
  exact ⟨k,digit_witness_le digits,sum⟩

theorem uniform_length {lo hi : Nat} {u : Coordinates F} (hq : 2^254 ≤ q)
    (order : lo ≤ hi) (bound : hi ≤ capacity)
    (lower : Digits.Equations m (u.minus (feePoint m lo)) (capacity-1))
    (upper : Digits.Equations m ((feePoint m hi).minus u) (capacity-1)) :
    ∃ n, lo ≤ n ∧ n ≤ hi ∧ Represents m.direction u (m.ofNat n) := by
  obtain ⟨k,hk,repr⟩ := shifted lower
  obtain ⟨j,digits,other⟩ := Digits.normalized_value upper
  have hj := digit_witness_le digits
  have sum := extend_end other repr
  have top : Represents m.direction (feePoint m hi) (m.ofNat hi) := by
    simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
  unfold Represents at sum top
  rw [projection_add,projection_sub,sub_add] at sum
  have eq : j+(k+lo) = hi := lift_transfer hq (by omega) (by omega)
    (m.modulus (cancel m.nonzero (sum.symm.trans top)))
  exact ⟨k+lo,by omega,by omega,repr⟩

theorem covered_value {u lo hi} (hq : 2^254 ≤ q) (proof : Cover m u lo hi) :
    ∃ n, lo ≤ n ∧ n ≤ hi ∧ Represents m.direction u (m.ofNat n) := by
  induction proof with
  | exactValue n r =>
    exact ⟨n, Nat.le_refl _, Nat.le_refl _, project_binding _ _ _ _⟩
  | empty => exact ⟨0,Nat.le_refl _,Nat.le_refl _,zero_rep m⟩
  | uniform order bound low high => exact uniform_length hq order bound low high
  | @hidden u lo width eq =>
    obtain ⟨n,digits,rep⟩ := Digits.normalized_value eq
    have le := digit_witness_le digits
    refine ⟨n+lo, by omega, by omega, ?_⟩
    have fee : Represents m.direction (feePoint m lo) (m.ofNat lo) := by
      simp only [Represents,feePoint,Coordinates.proj,projection,mul_zero,sub_zero]
    have sum := extend_end rep fee
    unfold Represents at *
    rw [projection_add,projection_sub,sub_add] at sum
    exact sum
  | append _ _ ih jh =>
    obtain ⟨a,l,h,ra⟩ := ih
    obtain ⟨b,i,j,rb⟩ := jh
    exact ⟨a+b,by omega,by omega,extend_end ra rb⟩

theorem cover_exact {u lo hi n} (hq : 2^254 ≤ q) (cap : n ≤ capacity)
    (bound : hi ≤ 128*capacity) (rep : Represents m.direction u (m.ofNat n))
    (proof : Cover m u lo hi) : lo ≤ n ∧ n ≤ hi := by
  obtain ⟨x,l,h,rx⟩ := covered_value hq proof
  have eq : n = x := lift_transfer hq (by omega) (by omega)
    (m.modulus (cancel m.nonzero (rep.symm.trans rx)))
  omega

end OrdinalSerial
