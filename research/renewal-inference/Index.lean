import Tables

/-! A slot index and cached sums for the retained period. Keep duplicate
keys conservative, just like the list specification. -/
namespace Renewal.Fast
open Xad

abbrev Index := Std.HashMap Nat Range

def get (idx : Index) (key : Nat) : Range := idx.getD key .empty

def put (idx : Index) (r : Record) :=
  idx.insert r.slot (r.span.hull (get idx r.slot))

def index (t : Table) := t.foldl put (∅ : Index)

def seeded (key : Nat) (init : Range) : Table → Range
  | [] => init
  | r :: t => if r.slot = key then r.span.hull (seeded key init t) else seeded key init t

theorem commute (a b c : Range) : a.hull (b.hull c) = b.hull (a.hull c) := by
  simp only [Range.hull]
  congr 1 <;> omega

theorem seeded_hull (key : Nat) (init b : Range) (t : Table) :
    seeded key (b.hull init) t = b.hull (seeded key init t) := by
  induction t with
  | nil => rfl
  | cons r t ih =>
    simp only [seeded,ih]
    split
    · exact commute _ _ _
    · rfl

theorem get_after (idx : Index) (t : Table) (key) :
    get (t.foldl put idx) key = seeded key (get idx key) t := by
  induction t generalizing idx with
  | nil => rfl
  | cons r t ih =>
    rw [List.foldl_cons,ih,seeded]
    simp only [get,put,Std.HashMap.getD_insert,beq_iff_eq]
    split
    · next eq => rw [eq,seeded_hull]
    · rfl

theorem get_index (t : Table) (key : Nat) : get (index t) key = lookup key t := by
  rw [index,get_after,get,Std.HashMap.getD_emptyc]
  induction t with
  | nil => rfl
  | cons r t ih => rw [seeded,lookup,ih]

theorem extend (a b : Table) : b.foldl put (index a) = index (a ++ b) := by
  simp only [index,List.foldl_append]

/-- Every pair stores the sum of clipped minima and the sum of excesses
above the same threshold. Five pairs, the hull and a count suffice at all heights. -/
structure Totals where
  size : Nat
  hull : Range
  zero : Range
  one : Range
  tailShare : Range
  firstShare : Range
  maximum : Range
  deriving Repr, DecidableEq

def sumBy (f : Record → Nat) (t : Table) := t.foldl (fun n r => n + f r) 0

theorem sumBy_total (f : Record → Nat) (t : Table) : sumBy f t = total f t := by
  suffices ∀ n : Nat, t.foldl (fun k r => k + f r) n = n + total f t by
    simpa only [sumBy,Nat.zero_add] using this 0
  induction t with
  | nil => intro; rfl
  | cons r t ih =>
    intro n; rw [List.foldl_cons,ih,total_cons,Nat.add_assoc]

def tally (t : Table) (p : Nat) := Range.mk (sumBy (capped p) t) (sumBy (excess p) t)

def summary (t : Table) : Totals :=
  ⟨t.length,extrema t,tally t 0,tally t 1,tally t 375,tally t 16500,tally t capacity⟩

def bounds (z : Range) (n k p : Nat) : Range := ⟨z.lo - (n-k)*p,z.hi+k*p⟩

def rest (z : Totals) (k : Nat) : Range :=
  if k = 0 then .exact 0 else
    (copies z.hull k).meet <| (bounds z.zero z.size k 0).meet ((bounds z.one z.size k 1).meet
      ((bounds z.tailShare z.size k 375).meet ((bounds z.firstShare z.size k 16500).meet
        (bounds z.maximum z.size k capacity))))

theorem residual_lookup (t : Table) (k : Nat) :
    rest (summary t) k = population t k := by
  simp only [rest,summary,bounds,tally,sumBy_total,population,residual]

def row (idx : Index) : List Nat → Range
  | [] => .empty
  | k :: ks => (get idx k).hull (row idx ks)

def estimate (idx : Index) : List (List Nat) → Range
  | [] => .exact 0
  | r :: rs => (row idx r).add (estimate idx rs)

theorem row_index (t : Table) (ks) : row (index t) ks = Renewal.row t ks := by
  induction ks with
  | nil => rfl
  | cons k ks ih => rw [row,Renewal.row,get_index,ih]

theorem estimate_index (t : Table) (rs) : estimate (index t) rs = Renewal.estimate t rs := by
  induction rs with
  | nil => rfl
  | cons r rs ih => rw [estimate,Renewal.estimate,row_index,ih]

def fare (idx : Index) (p : RenewalInput) : Range :=
  let v := row idx p.ring
  ⟨max v.lo (p.fee+1),match p.offer with | none => v.hi | some k => min k v.hi⟩

def receipt (idx : Index) (p : RenewalInput) : Record :=
  ⟨p.dest,(fare idx p).sub (.exact p.fee)⟩

def sumInputs (idx : Index) : List RenewalInput → Range
  | [] => .exact 0
  | p :: ps => (fare idx p).add (sumInputs idx ps)

def incoming (a : Index) : List Sheet → Range
  | [] => .exact 0
  | .standard .. :: ss => (Range.exact 0).add (incoming a ss)
  | .cross ps :: ss => (sumInputs a ps).add (incoming a ss)

def additions (a b : Index) : List Sheet → Table
  | [] => []
  | .standard rs dest f _ :: ss =>
      (split ((estimate b rs).sub (.exact f)) dest).map limited ++ additions a b ss
  | .cross ps :: ss => ps.map (receipt a) ++ additions a b ss

theorem fare_index (t : Table) (a) : fare (index t) a = a.gross t := by
  simp only [fare,row_index,RenewalInput.gross]
  cases a.offer <;> rfl

theorem sumInputs_index (t : Table) (ps) :
    sumInputs (index t) ps = Renewal.sumInputs t ps := by
  induction ps with
  | nil => rfl
  | cons p ps ih => rw [sumInputs,Renewal.sumInputs,fare_index,ih]

theorem incoming_index (a : Table) (ss) :
    incoming (index a) ss = Renewal.incoming a ss := by
  induction ss with
  | nil => rfl
  | cons s ss ih =>
    cases s <;> simp only [incoming,Renewal.incoming,Sheet.imports,sumInputs_index,ih]

theorem additions_index (a b : Table) (ss) :
    additions (index a) (index b) ss = Renewal.additions a b ss := by
  have eq : receipt (index a) = RenewalInput.receipt a := by
    funext p; simp only [receipt,RenewalInput.receipt,fare_index]
  induction ss with
  | nil => rfl
  | cons s ss ih =>
    cases s <;> simp only [additions,Renewal.additions,Sheet.outputs,estimate_index,eq,ih]

end Renewal.Fast
