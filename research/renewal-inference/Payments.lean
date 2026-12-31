import Quotation

/-! No declared renewal width on the basic path. The public data are the ordinary slot
references, destination slots, fees and burns. The existing fee and
resulting credit stay associated with each individual input. -/
namespace Renewal
open Xad Xad.Scalar OrdinalSerial
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

structure RenewalInput where
  ring : List Nat
  dest : Nat
  fee : Nat
  offer : Option Nat := none
  deriving Repr, DecidableEq

inductive Sheet where
  | standard (inputs : List (List Nat)) (dest : List Nat) (fee burn : Nat)
  | cross (members : List RenewalInput)
  deriving Repr, DecidableEq

def RenewalInput.gross (t : Table) (p : RenewalInput) : Range :=
  let v := row t p.ring
  ⟨max v.lo (p.fee+1),match p.offer with | none => v.hi | some k => min k v.hi⟩

def RenewalInput.receipt (t : Table) (p : RenewalInput) : Record :=
  ⟨p.dest,(p.gross t).sub (.exact p.fee)⟩

def sumInputs (t : Table) : List RenewalInput → Range
  | [] => .exact 0
  | p :: ps => (p.gross t).add (sumInputs t ps)

def Sheet.fee : Sheet → Nat
  | .standard _ _ f _ => f
  | .cross ps => total RenewalInput.fee ps

def Sheet.burn : Sheet → Nat
  | .standard _ _ _ b => b
  | .cross _ => 0

def Sheet.old : Sheet → Nat
  | .standard .. => 0
  | .cross ps => ps.length

def Sheet.now : Sheet → Nat
  | .standard rows .. => rows.length
  | .cross _ => 0

def Sheet.imports (prior : Table) : Sheet → Range
  | .standard .. => .exact 0
  | .cross ps => sumInputs prior ps

/-- A split only gives an upper bound on each child. Keep the sum's
lower bound when there is just one output. This also covers zero-valued locks. -/
def split (net : Range) (dest : List Nat) : Table :=
  dest.map fun slot => ⟨slot, if dest.length = 1 then net else ⟨0,net.hi⟩⟩

/-- Saturate every public split/merge estimate at the amount ceiling.
Repeated merges of the same decoys must not grow the interval without bound. -/
def limited (r : Record) : Record := ⟨r.slot,r.span.clip capacity⟩

theorem Aligned.limited {t cs} (a : Aligned t cs) (cap : ∀ c ∈ cs, c.atoms ≤ capacity) :
    Aligned (t.map Renewal.limited) cs := by
  induction a with
  | nil => exact .nil
  | @cons _ _ r c eq h _ ih =>
    have inside := h.clip capacity
    rw [Nat.min_eq_left (cap c (by simp))] at inside
    exact .cons eq inside (ih (fun d hd => cap d (by simp [hd])))

def Sheet.outputs (prior now : Table) : Sheet → Table
  | .standard inputs dest fee _ => (split ((estimate now inputs).sub (.exact fee)) dest).map limited
  | .cross ps => ps.map (RenewalInput.receipt prior)

def incoming (prior : Table) : List Sheet → Range
  | [] => .exact 0
  | h :: t => (h.imports prior).add (incoming prior t)

def additions (prior now : Table) : List Sheet → Table
  | [] => []
  | h :: t => h.outputs prior now ++ additions prior now t

def ordinary (p : Payment) :=
  Sheet.standard (p.current.map slots) (p.outputs.map Coin.slot) p.fee p.burn

def renewalInput (m : Encoding F q) (offer : Option Nat) (a : Lane F) : RenewalInput :=
  ⟨slots (a.ring.chosen m),a.out.slot,a.fee,offer⟩

/-- Preserve exactly the lane grouping of the interpreted payment.
Quantities and real choices remain private proof witnesses. -/
inductive Render (m : Encoding F q) (old now : List Coin) :
    Payment → Coordinates F → Sheet → Prop
  | standard {p} : Evidence m old now p → p.old = [] → p.burn ≤ p.fee →
      Render m old now p (zeroEnd m) (ordinary p)
  | cross {lanes : List (Lane F)} {coords} {offer} :
      (∀ a ∈ lanes, Pricing m old coords a offer) →
      (lanes.length = 1 ∨ lanes.length = 64) → total Lane.fee lanes ≤ capacity →
      Render m old now
        ⟨debits m lanes, [], lanes.map Lane.out,
          value (lanes.map Lane.out) + total Lane.fee lanes, total Lane.fee lanes, 0⟩
        (creditTotal m coords (total Lane.fee lanes) (lanes.map Lane.out))
        (.cross (lanes.map (renewalInput m offer)))

inductive ShowAll (m : Encoding F q) (old now : List Coin) :
    List Payment → Coordinates F → List Sheet → Prop
  | nil : ShowAll m old now [] (zeroEnd m) []
  | cons {p u a ps v rest} : Render m old now p u a → ShowAll m old now ps v rest →
      ShowAll m old now (p::ps) (u.plus v) (a::rest)

omit [Laws F] in
theorem Render.piece {old now p u a} (r : Render m old now p u a) :
    Piece m old now p u := by
  cases r with
  | standard proof nil burn => exact .current proof nil burn
  | cross rows count fees => exact .cross (fun a ha => (rows a ha).lane) count fees

omit [Laws F] in
theorem ShowAll.scan {old now ps u sheets} (showing : ShowAll m old now ps u sheets) :
    Scan m old now ps u := by
  induction showing with
  | nil => exact .nil
  | cons p _ ih => exact .cons p.piece ih

def Sheet.unquoted : Sheet → Bool
  | .standard .. => true
  | .cross ps => ps.all fun p => p.offer.isNone

omit [Laws F] in
theorem no_extra_data {old now ps u} (scan : Scan m old now ps u) :
    ∃ sheets, ShowAll m old now ps u sheets ∧ sheets.all Sheet.unquoted = true := by
  induction scan with
  | nil => exact ⟨[],.nil,rfl⟩
  | cons piece _ ih =>
    obtain ⟨rest,t,basic⟩ := ih
    cases piece with
    | current proof nil burn => exact ⟨_,.cons (.standard proof nil burn) t,basic⟩
    | cross rows count fees =>
      refine ⟨_,.cons (.cross (offer := none) (fun a ha => .plain (rows a ha)) count fees) t,?_⟩
      simp [List.all_cons,Sheet.unquoted,renewalInput,basic]

theorem member_value {c : Coin} {cs} (hc : c ∈ cs) : c.atoms ≤ value cs := by
  unfold value
  induction cs with
  | nil => simp at hc
  | cons d ds ih =>
    rw [total_cons]
    rcases List.mem_cons.mp hc with rfl | tail
    · omega
    · have := ih tail
      omega

theorem same_bound {cs : List Coin} {b : Range} (h : ∀ c ∈ cs, b.Has c.atoms) :
    Aligned (cs.map fun c => ⟨c.slot,b⟩) cs := by
  induction cs with
  | nil => exact .nil
  | cons c cs ih => exact .cons rfl (h _ (by simp)) (ih (fun d hd => h d (by simp [hd])))

theorem split_aligned {cs net} (h : Range.Has net (value cs)) :
    Aligned (split net (cs.map Coin.slot)) cs := by
  simp only [split,List.length_map,List.map_map,Function.comp_def]
  apply same_bound
  intro c hc
  split
  · rename_i one
    cases cs with
    | nil => simp at hc
    | cons hd tl =>
      simp only [List.length_cons,Nat.succ.injEq,List.length_eq_zero] at one
      subst tl
      rw [List.mem_singleton.mp hc]
      simpa only [value,total_cons,total_nil,Nat.add_zero] using h
  · exact ⟨Nat.zero_le _,Nat.le_trans (member_value hc) h.2⟩

theorem renewalInput_price {t old coords a offer} (hq : 2^254 ≤ q) (align : Aligned t old)
    (ok : Pricing m old coords a offer) :
    ((renewalInput m offer a).gross t).Has (a.out.atoms + a.fee) := by
  have observed := selected_slot align (read_candidate ok.lane.ring)
  rw [exact_lane hq ok.lane] at observed
  have pos := ok.lane.receipt.positive
  refine ⟨Nat.max_le.mpr ⟨observed.1,by simp only [renewalInput]; omega⟩,?_⟩
  cases offer with
  | none => exact observed.2
  | some _ => exact Nat.le_min.mpr ⟨ok.bound,observed.2⟩

theorem sumInputs_values {t old coords lanes offer} (hq : 2^254 ≤ q) (align : Aligned t old)
    (ok : ∀ a ∈ lanes, Pricing m old coords a offer) :
    (sumInputs t (lanes.map (renewalInput m offer))).Has
      (value (lanes.map Lane.out) + total Lane.fee lanes) ∧
    Aligned ((lanes.map (renewalInput m offer)).map (RenewalInput.receipt t)) (lanes.map Lane.out) := by
  induction lanes with
  | nil => exact ⟨Range.point _,.nil⟩
  | cons a xs ih =>
    obtain ⟨sum,rest⟩ := ih (fun z hz => ok z (by simp [hz]))
    have h := renewalInput_price hq align (ok a (by simp))
    have net := h.sub (Range.point a.fee)
    rw [Nat.add_sub_cancel] at net
    refine ⟨?_,.cons rfl net rest⟩
    have parts := h.add sum
    rw [Nat.add_add_add_comm] at parts
    exact parts

structure Line (prior now : Table) (p : Payment) (a : Sheet) : Prop where
  old : a.old = p.old.length
  current : a.now = p.current.length
  fee : a.fee = p.fee
  burn : a.burn = p.burn
  gross : (a.imports prior).Has p.moved
  outputs : Aligned (a.outputs prior now) p.outputs

theorem render_bounds {t u old now p x a} (hq : 2^254 ≤ q)
    (prev : Aligned t old) (present : Aligned u now) (r : Render m old now p x a) :
    Line t u p a := by
  have bal := (piece_facts hq r.piece).1.balanced
  cases r with
  | standard proof nil burn =>
    have zero : p.inOld = 0 := by simp [Payment.inOld,nil,selected,value]
    have moved := bal.migration
    have eq := bal.payment
    have range := (selected_total present bal.linksNow bal.lookupNow).sub (Range.point p.fee)
    have priced : value (selected p.current) - p.fee = value p.outputs := by
      change p.inNow - p.fee = p.credit
      omega
    rw [priced] at range
    refine ⟨by simp [ordinary,Sheet.old,nil], by simp [ordinary,Sheet.now],
      rfl,rfl,?_,(split_aligned range).limited (evidence_local hq proof).newRange⟩
    rw [← moved, zero]
    exact Range.point _
  | @cross lanes coords offer rows _ _ =>
    obtain ⟨sum,outputs⟩ := sumInputs_values hq prev rows
    exact ⟨by simp [Sheet.old,debits],rfl,total_map _ _ _,rfl,sum,outputs⟩

structure Summary (prior now : Table) (p : Payment) (sheets : List Sheet) : Prop where
  old : total Sheet.old sheets = p.old.length
  current : total Sheet.now sheets = p.current.length
  fee : total Sheet.fee sheets = p.fee
  burn : total Sheet.burn sheets = p.burn
  gross : (incoming prior sheets).Has p.moved
  outputs : Aligned (additions prior now sheets) p.outputs

theorem summary {t u old now ps x sheets} (hq : 2^254 ≤ q)
    (prev : Aligned t old) (present : Aligned u now) (r : ShowAll m old now ps x sheets) :
    Summary t u (collect ps) sheets := by
  induction r with
  | nil => exact ⟨rfl,rfl,rfl,rfl,Range.point _,.nil⟩
  | @cons _ _ _ _ _ _ one _ ih =>
    have h := render_bounds hq prev present one
    exact ⟨by simp only [total_cons,collect,join,List.length_append,h.old,ih.old],
      by simp only [total_cons,collect,join,List.length_append,h.current,ih.current],
      by simp only [total_cons,collect,join,h.fee,ih.fee],
      by simp only [total_cons,collect,join,h.burn,ih.burn],
      h.gross.add ih.gross,h.outputs.append ih.outputs⟩

end Renewal
