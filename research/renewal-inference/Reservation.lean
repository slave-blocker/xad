import Refinement

/-! Conservative solo reservations. The public state has an unallocated
prior budget and a current upper bound. Only their sum bounds all live
value. The prior budget alone can be smaller than the older receipts.
The proof is for the integer rule and checked payment equations. A
usable ring bound is required, including after local pruning. -/
namespace Renewal.Reservation
open Xad Xad.Scalar
open OrdinalSerial (Frame materialize due)

structure Book where
  pools : Pools
  active : Bool
  prior : Catalog
  now : Catalog
  deriving Repr, DecidableEq

def beginBook : Book := ⟨genesis,false,vacant,vacant⟩

/-- This tape simply adapts the public catalogs to the existing debit
lemmas. No unstated exact balance is introduced by this adapter. -/
def Book.tape (v : Book) : Tape :=
  ⟨v.pools.tip,⟨0,v.pools.stock⟩,⟨0,v.pools.current⟩,v.prior,v.now,⟨0,capacity⟩⟩

def reserved (v : Book) (b : Notice) := (incoming v.prior.table b.sheets).hi

def header (v : Book) (b : Notice) : Master :=
  ⟨b.height,v.pools.current,reserved v b,b.fees,b.burn,b.extra,
    v.pools.current + reserved v b + b.issuance - b.burn⟩

def uncertain (v : Book) (b : Notice) : Bool := v.active || decide (0 < reserved v b)

def reference (t : Table) (k : Nat) : Bool :=
  match t.filter (fun r => r.slot == k) with
  | [r] => decide (r.span.lo ≤ r.span.hi ∧ r.span.hi ≤ capacity)
  | _ => false

def solos (t : Table) : Sheet → Bool
  | .standard .. => true
  | .cross [a] =>
    a.offer.isNone && decide (a.ring.length = 16 ∧ a.ring.Nodup) &&
      a.ring.all (reference t) && decide (2 ≤ a.fee ∧ a.fee < (row t a.ring).hi)
  | .cross _ => false

theorem max_price (g x y : Nat) :
    max (cutAmount g x) (cutAmount g y) = cutAmount g (max x y) := by
  rcases Nat.le_total x y with left | right
  · rw [Nat.max_eq_right left,Nat.max_eq_right (cut_mono left g)]
  · rw [Nat.max_eq_left right,Nat.max_eq_left (cut_mono right g)]

theorem lookup_price (g k : Nat) (t : Table) :
    (lookup k (t.map (price g))).hi = cutAmount g (lookup k t).hi := by
  induction t with
  | nil => simp [lookup,Range.empty,cutAmount]
  | cons r rs ih =>
    simp only [List.map_cons,price,lookup]
    split
    · simp only [Range.hull,ih,max_price]
    · exact ih

/-- Computing one reservation by pricing the largest nominal limit, as
in the Rust reader, equals taking the largest of the priced limits. -/
theorem ring_price (g : Nat) (t : Table) (ids : List Nat) :
    (row (t.map (price g)) ids).hi = cutAmount g (row t ids).hi := by
  induction ids with
  | nil => simp [row,Range.empty,cutAmount]
  | cons k ks ih =>
    simp only [row,Range.hull,lookup_price,ih,max_price]

theorem solo_price {a : RenewalInput} (plain : a.offer = none) (g : Nat) (t : Table) :
    (incoming (t.map (price g)) [.cross [a]]).hi =
      cutAmount g (row t a.ring).hi := by
  simp [incoming,Sheet.imports,sumInputs,Range.add,RenewalInput.gross,plain,ring_price,
    Range.exact]


/-- Exact, public miner and prover allocations, and the same public
integer checks as the original master applied to reserved backing. -/
def Check (v : Book) (b : Notice) (e : Nat) : Prop :=
  b.sheets.all (solos v.prior.table) = true ∧
  Monetary v.pools (header v b) e ∧
  total Award.atoms b.miner + b.burn = subsidy b.height + b.fees ∧
  total Award.atoms b.prover = b.extra ∧
  (uncertain v b = true → (header v b).created + due b.height ≤ retainedLimit)

instance (v b e) : Decidable (Check v b e) := by unfold Check; infer_instance

def post (v : Book) (b : Notice) : Book :=
  let pools := finish v.pools (header v b)
  let fresh := newAfter v.tape b
  if (header v b).seal then
    ⟨pools,false,fresh.reduce (header v b).created,vacant⟩
  else
    ⟨pools,uncertain v b,oldAfter v.tape b,fresh⟩

def check (v : Book) (b : Notice) (e : Nat) : Option Book :=
  if Check v b e then some (post v b) else none

structure Agreement (v : Book) (s : State) : Prop where
  tracked : Tracks v.tape s
  valid : v.pools.valid
  clear : v.active = false → s.pools.current = v.pools.current

theorem initial_agreement : Agreement beginBook initial := by
  refine ⟨⟨initial_sound,rfl,?_,?_,empty_index,empty_index,?_,rfl⟩,genesis_valid,fun _ => rfl⟩
  all_goals constructor <;> decide

variable {v : Book} {b : Notice} {e : Nat} {s : State}

theorem rejected (bad : ¬Check v b e) : check v b e = none := by
  simp [check,bad]

theorem public_identity (ok : Check v b e) :
    v.pools.stock + b.issuance =
      (post v b).pools.stock + b.burn + expiry v.pools (header v b) + reduction (header v b) := by
  have eq := stock_identity ok.2.1
  unfold post
  split <;> exact eq

theorem upper (tr : Agreement v s) :
    s.pools.stock ≤ v.pools.stock ∧ s.pools.current ≤ v.pools.current :=
  ⟨tr.tracked.stock.2,tr.tracked.current.2⟩

theorem clear_header (quiet : uncertain v b = false) :
    v.active = false ∧ reserved v b = 0 := by
  simpa [uncertain] using quiet

/-- Unallocated backing alone need not cover older claims. -/
theorem prior_allowance (tr : Agreement v s) :
    s.pools.prior ≤ v.pools.prior + (v.pools.current - s.pools.current) := by
  have bound := upper tr
  unfold Pools.stock at bound
  omega

variable {F : Type} {q : Nat} {f : Frame F} {ss : List Sheet}

theorem reserve_covers (h : Report q v.tape s f ss) :
    f.batch.moved ≤ reserved v (notice f ss) := h.seen.gross.2

theorem receipt_bound (tr : Agreement v s) (h : Report q v.tape s f ss) :
    (materialize s f).master.created ≤ (header v (notice f ss)).created := by
  have bound := (upper tr).2
  have cover := reserve_covers h
  change s.pools.current + f.batch.moved + f.issue - f.batch.burn ≤
    v.pools.current + reserved v (notice f ss) + f.issue - total Sheet.burn ss
  rw [h.seen.burn]
  omega

theorem reduction_rule (tr : Agreement v s) (h : Report q v.tape s f ss)
    (ok : Check v (notice f ss) e) :
    let actual := (materialize s f).master.created
    let public := (header v (notice f ss)).created
    actual = public ∨ (actual ≤ retainedLimit ∧ public ≤ retainedLimit) := by
  have bound := receipt_bound tr h
  by_cases quiet : uncertain v (notice f ss) = false
  · obtain ⟨old,zero⟩ := clear_header quiet
    have funds := reserve_covers h
    have none : f.batch.moved = 0 := by omega
    left
    change s.pools.current + f.batch.moved + f.issue - f.batch.burn =
      v.pools.current + reserved v (notice f ss) + f.issue - total Sheet.burn ss
    rw [tr.clear old,none,zero,h.seen.burn]
  · have guard := ok.2.2.2.2 (by simpa using quiet)
    right
    exact ⟨by omega,by omega⟩

theorem price_exact (tr : Agreement v s) (h : Report q v.tape s f ss)
    (ok : Check v (notice f ss) e) :
    let actual := (materialize s f).master
    let public := header v (notice f ss)
    reduction actual = reduction public ∧
      ∀ a, scaled actual.created a = scaled public.created a := by
  have same : (materialize s f).master.seal = (header v (notice f ss)).seal := rfl
  rcases reduction_rule tr h ok with eq | ⟨low,high⟩
  · simp [reduction,same,eq]
  · simp [reduction,same,Nat.sub_eq_zero_of_le low,Nat.sub_eq_zero_of_le high,
      scaled,cutAmount,if_pos low,if_pos high]

theorem next_bound (tr : Agreement v s) (h : Report q v.tape s f ss)
    (ok : Check v (notice f ss) e) :
    let real := finish s.pools (materialize s f).master
    let book := finish v.pools (header v (notice f ss))
    real.stock ≤ book.stock ∧ real.current ≤ book.current := by
  have old := (upper tr).1
  have bound := receipt_bound tr h
  have paid := h.debits_paid tr.tracked
  have charged := paid.gross
  have burn := paid.covered
  have mark : reserved v (notice f ss) ≤ v.pools.prior := ok.2.1.2.2.2.2.2.1
  have debit : total Sheet.burn ss = f.batch.burn := h.seen.burn
  unfold Pools.stock at old
  change s.pools.current + f.batch.moved + f.issue - f.batch.burn ≤
    v.pools.current + reserved v (notice f ss) + f.issue - total Sheet.burn ss at bound
  simp only [finish,Master.seal,header,materialize,Pools.stock,Notice.burn,
    Notice.issuance,Frame.issue,notice] at *
  split <;> simp only <;> omega

/-- The actual monetary step follows from the visible budget and checked
debits. The validator is never given an exact hidden pool balance. -/
theorem accepted (tr : Agreement v s) (h : Report q v.tape s f ss)
    (ok : Check v (notice f ss) e) : Accepted q s (materialize s f) e := by
  obtain ⟨order,earn,allowance,room,_,_,_,_,_,_,postRoom⟩ := ok.2.1
  have mine := ok.2.2.1
  have award := ok.2.2.2.1
  have deb := h.debits_paid tr.tracked
  have tip : v.pools.tip = s.pools.tip := tr.tracked.tip
  rw [tip] at order room
  have fit := Nat.le_trans (Nat.add_le_add_right
    (Nat.add_le_add_right (upper tr).1 _) _) room
  have cap := tr.tracked.sound.valid.2.1
  have debit := deb.gross
  have cost := deb.covered
  unfold Pools.stock at cap
  refine ⟨⟨order,earn,allowance,fit,rfl,deb.gross,deb.covered,deb.costs,deb.funded,?_,
    Nat.le_trans (Nat.add_le_add_right (next_bound tr h ok).1 _) postRoom⟩,
    h.payments (show f.batch.moved ≤ capacity by omega),
    h.distinct,h.fresh,rfl,rfl,rfl,?_⟩
  · change s.pools.current + f.batch.moved + f.issue - f.batch.burn + f.batch.burn =
      s.pools.current + f.batch.moved + f.issue
    omega
  · simp only [notice,reward_sum,Notice.burn,Notice.fees,h.seen.fee,h.seen.burn] at mine award
    change value (f.miners ++ f.provers) + f.batch.burn = f.issue + f.batch.fee
    unfold value at *
    rw [total_append,Frame.issue]
    omega

theorem post_agreement (hq : 2^254 ≤ q) (tr : Agreement v s)
    (h : Report q v.tape s f ss) (ok : Check v (notice f ss) e) :
    Agreement (post v (notice f ss)) (advance s (materialize s f)) := by
  have acc := accepted tr h ok
  have safe := step_sound hq tr.tracked.sound acc
  obtain ⟨stock,now⟩ := next_bound tr h ok
  obtain ⟨old,cur⟩ := h.catalogs tr.tracked
  have exactNow : value (remainingNow s (materialize s f)).left =
      (materialize s f).master.created := by
    have step := (exact_charges hq tr.tracked.sound acc).2
    have eq := acc.publicCheck.2.2.2.2.2.2.2.2.2.1
    have carry := acc.publicCheck.2.2.2.2.1
    rw [carry,← tr.tracked.exactCurrent] at eq
    omega
  have pubvalid := finish_valid tr.valid ok.2.1
  have same : (header v (notice f ss)).seal = (materialize s f).master.seal := rfl
  have rest : (advance s (materialize s f)).pools.prior -
      value (advance s (materialize s f)).prior.left ≤ capacity := by
    have cap := safe.valid.2.1
    unfold Pools.stock at cap
    omega
  have numeric : (post v (notice f ss)).pools = finish v.pools (header v (notice f ss)) := by
    unfold post
    split <;> rfl
  refine ⟨⟨safe,?_,⟨Nat.zero_le _,?_⟩,⟨Nat.zero_le _,?_⟩,?_,?_,⟨Nat.zero_le _,rest⟩,?_⟩,
    numeric.symm ▸ pubvalid,?_⟩
  · change (post v (notice f ss)).pools.tip = _
    rw [numeric,advance_pools]
    simp only [finish,same]
    split <;> rfl
  · change _ ≤ (post v (notice f ss)).pools.stock
    rw [numeric,advance_pools]
    exact stock
  · change _ ≤ (post v (notice f ss)).pools.current
    rw [numeric,advance_pools]
    exact now
  all_goals by_cases cut : (materialize s f).master.seal
  all_goals simp only [Book.tape,post,same,advance,finish,cut,if_false,if_true] at *
  · have eq := (price_exact tr h ok).2
    constructor
    · simp only [roll,Catalog.reduce]
      rw [funext eq]
      exact cur.align.price _
    · exact cur.sub.map _
    · simpa only [roll,Catalog.reduce,List.length_map] using cur.count
  · exact old
  · exact empty_index
  · exact cur
  · rfl
  · exact exactNow
  · intro _; trivial
  · intro quiet
    obtain ⟨active,zero⟩ := clear_header quiet
    have bound := reserve_covers h
    have none : f.batch.moved = 0 := by omega
    change s.pools.current + f.batch.moved + f.issue - f.batch.burn =
      v.pools.current + reserved v (notice f ss) + f.issue - total Sheet.burn ss
    rw [tr.clear active,none,zero,h.seen.burn]

variable [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F] {m : Encoding F q}

/-- All accepted branches, including arbitrarily many seals. The public
and exact books have different expiry totals. They have identical
issuance, fees, burns, rewards and individual conversion rules. -/
inductive Branch (m : Encoding F q) : Book → State → Nat → Nat → Nat → Prop
  | start : Branch m beginBook initial 0 0 0
  | next {v s issued removed retired} {f : Frame F} {ss e} :
      Branch m v s issued removed retired →
      Checked m s f ss → Check v (notice f ss) e →
      Branch m (post v (notice f ss)) (advance s (materialize s f))
        (issued + f.issue)
        (removed + f.batch.burn + expiry s.pools (materialize s f).master +
          reduction (materialize s f).master)
        (retired + f.batch.burn + expiry v.pools (header v (notice f ss)) +
          reduction (header v (notice f ss)))

theorem histories {issued removed retired} (hq : 2^254 ≤ q)
    (run : Branch m v s issued removed retired) :
    Agreement v s ∧ issued = s.pools.stock + removed ∧ issued = v.pools.stock + retired := by
  induction run with
  | start => exact ⟨initial_agreement,rfl,rfl⟩
  | @next v s i l r f ss e _ checked ok ih =>
    obtain ⟨tr,real,pub⟩ := ih
    have h := report hq tr.tracked checked
    have exactStep := stock_identity (accepted tr h ok).publicCheck
    have budget := public_identity ok
    have fee : (notice f ss).burn = f.batch.burn := h.seen.burn
    have issue : (notice f ss).issuance = f.issue := rfl
    have actualIssue : (materialize s f).master.issue = f.issue := rfl
    have actualBurn : (materialize s f).master.burn = f.batch.burn := rfl
    refine ⟨post_agreement hq tr h ok,?_,?_⟩
    · rw [advance_pools]
      omega
    · omega

theorem conservation {issued removed retired} (hq : 2^254 ≤ q)
    (run : Branch m v s issued removed retired) :
    s.outstanding ≤ s.pools.stock ∧ s.pools.stock ≤ v.pools.stock ∧
    v.pools.stock + miningReserve v.pools.tip ≤ capacity ∧
    issued = s.pools.stock + removed ∧ issued = v.pools.stock + retired ∧
    retired ≤ removed := by
  obtain ⟨tr,actual,pub⟩ := histories hq run
  have bound := (upper tr).1
  exact ⟨(backed tr.tracked.sound).1,bound,tr.valid.2.1,actual,pub,by omega⟩

end Renewal.Reservation
