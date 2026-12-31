import Endpoint

/-! The public scanner has no current carry or prior remainder. A proof
witness reconstructs a reference monetary step from accepted evidence. -/
namespace OrdinalSerial
open Xad Xad.Scalar
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

structure View (F : Type) where
  tip : Nat
  stockLo : Nat
  stockHi : Nat
  nowLo : Nat
  nowHi : Nat
  endpoint : Coordinates F

def start (m : Encoding F q) : View F := ⟨0,0,0,0,0,zeroEnd m⟩

/-- 'used' and State exist only in the refinement proof. -/
structure Tracks (m : Encoding F q) (v : View F) (s : State) (used : Nat) : Prop where
  sound : Sound s
  tip : v.tip = s.pools.tip
  stock : v.stockLo ≤ s.pools.stock ∧ s.pools.stock ≤ v.stockHi
  bounds : v.nowLo ≤ s.pools.current ∧ s.pools.current ≤ v.nowHi
  origin : s.pools.prior + used ≤ capacity
  position : Represents m.direction v.endpoint (m.ofNat used)

theorem started (m : Encoding F q) : Tracks m (start m) initial 0 :=
  ⟨initial_sound,rfl,⟨Nat.le_refl _,Nat.le_refl _⟩,⟨Nat.le_refl _,Nat.le_refl _⟩,
    Nat.zero_le _,zero_rep m⟩

structure Frame (F : Type) where
  height : Nat
  payments : List Payment
  miners : List Coin
  provers : List Coin
  award : Nat
  delta : Coordinates F
  lo : Nat
  hi : Nat

def Frame.batch (f : Frame F) := collect f.payments
def Frame.tags (f : Frame F) := stamps (f.batch.old ++ f.batch.current)
def Frame.issue (f : Frame F) := subsidy f.height + f.award
def Frame.seal (f : Frame F) := f.height % period = 0
instance (f : Frame F) : Decidable f.seal := inferInstanceAs (Decidable (f.height % period = 0))

def newLow (v : View F) (f : Frame F) := v.nowLo + f.lo + f.issue - f.batch.burn
def newHigh (v : View F) (f : Frame F) :=
  min (v.nowHi + f.hi + f.issue - f.batch.burn) (v.stockHi + f.issue - f.batch.burn)

def unambiguous (lo hi : Nat) := hi ≤ retainedLimit ∨ lo = hi

def update (m : Encoding F q) (v : View F) (f : Frame F) : View F :=
  if f.seal then
    ⟨f.height,min (newLow v f) retainedLimit,min (newHigh v f) retainedLimit,0,0,zeroEnd m⟩
  else
    ⟨f.height,v.stockLo + f.issue - f.batch.burn,v.stockHi + f.issue - f.batch.burn,
     newLow v f,newHigh v f,v.endpoint.plus f.delta⟩

/-- Set aside the scheduled miners through the end of this period.
A block with uncertain pricing must leave a quiet path to the next cut. -/
def due (height : Nat) :=
  if height % period = 0 then 0 else (period - height % period) * subsidy height

/-- Payout amounts are public. Scan denotes interpreted checks on parent
records. All selectors and amounts of confidential payments are ghosts.
The caller supplies the independently verified entitlement. -/
structure Admit (m : Encoding F q) (v : View F) (s : State) (f : Frame F) (e : Nat) : Prop where
  height : f.height = nextHeight v.tip
  earned : f.award = e
  allowed : f.award = 0 ∨ 20 ≤ f.award ∧ f.award ≤ maxProver
  room : v.stockHi + miningReserve v.tip + f.award ≤ capacity
  scan : Scan m s.prior.issued s.current.issued f.payments f.delta
  distinct : f.tags.Nodup
  fresh : ∀ t ∈ f.tags, t ∉ s.marks
  miner : value f.miners + f.batch.burn = subsidy f.height + f.batch.fee
  prover : value f.provers = f.award
  bands : (f.lo = 0 ∧ f.hi = capacity) ∨ Cover m f.delta f.lo f.hi
  width : f.hi ≤ 128 * capacity
  guard : newLow v f = newHigh v f ∨ newHigh v f + due f.height ≤ retainedLimit
  reserve : (update m v f).stockHi + miningReserve f.height ≤ capacity

/-- No member of this reconstructed Master is supplied as private advice
to Admit. Old and current refer to effective, unconsumed credits. -/
def materialize (s : State) (f : Frame F) : Block :=
  ⟨⟨f.height,s.pools.current,f.batch.moved,f.batch.fee,f.batch.burn,f.award,
    s.pools.current + f.batch.moved + f.issue - f.batch.burn⟩,
    f.payments, f.miners ++ f.provers⟩

def nextPos (used : Nat) (f : Frame F) := if f.seal then 0 else used + f.batch.moved

variable {v : View F} {s : State} {used : Nat} {f : Frame F} {e : Nat}

theorem charges (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    f.batch.moved ≤ s.pools.prior ∧ f.batch.burn ≤ s.pools.current ∧
    f.batch.burn ≤ f.batch.fee ∧ f.batch.fee ≤ s.pools.current + f.batch.moved := by
  have facts : Facts m _ _ f.batch f.delta := (scan_facts hq ok.scan).1
  have b := facts.balanced
  have nd := ok.distinct
  have fresh := ok.fresh
  unfold Frame.tags stamps at nd fresh
  rw [List.map_append, List.Nodup, List.pairwise_append] at nd
  rw [List.map_append] at fresh
  have prev := redeemable tr.sound.priorCover (List.Subset.refl _)
    b.linksOld b.lookupOld (fun t ht => fresh t (List.mem_append.mpr (.inl ht)))
  have recent : s.recentMarks ⊆ s.marks := fun _ h => List.mem_append.mpr (.inr h)
  have now := redeemable tr.sound.currentCover recent b.linksNow b.lookupNow
    (fun t ht => fresh t (List.mem_append.mpr (.inr ht)))
  have priorDebit := debit_exact prev (no_double_debit b.linksOld nd.1)
  have nowDebit := debit_exact now (no_double_debit b.linksNow nd.2.1)
  have hp := tr.sound.priorBound
  have hc := tr.sound.currentBound
  have eq := b.payment
  have moved := b.migration
  have burn := facts.funded
  have fee := facts.fee
  unfold Payment.inOld Payment.inNow at *
  omega

theorem bounds (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    f.lo ≤ f.batch.moved ∧ f.batch.moved ≤ f.hi ∧
    newLow v f ≤ (materialize s f).master.created ∧
    (materialize s f).master.created ≤ newHigh v f := by
  have debit := (charges hq tr ok).1
  have origin := tr.origin
  have range : f.lo ≤ f.batch.moved ∧ f.batch.moved ≤ f.hi := by
    rcases ok.bands with free | cert
    · omega
    · exact cover_exact hq (by omega) ok.width (scan_facts hq ok.scan).1.priced cert
  have now := tr.bounds
  have stock := tr.stock
  unfold Pools.stock at stock
  simp only [newLow,newHigh,materialize]
  omega

theorem close_exact (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    (materialize s f).master.created - retainedLimit = newHigh v f - retainedLimit ∧
    ∀ x, cutAmount (materialize s f).master.created x = cutAmount (newHigh v f) x := by
  obtain ⟨_,_,lo,hi⟩ := bounds hq tr ok
  rcases ok.guard with eq | small
  · have same : (materialize s f).master.created = newHigh v f := by omega
    rw [same]
    exact ⟨rfl, fun _ => rfl⟩
  · have a : (materialize s f).master.created ≤ retainedLimit := by omega
    have b : newHigh v f ≤ retainedLimit := by omega
    exact ⟨by omega, fun _ => by simp only [cutAmount,if_pos a,if_pos b]⟩

theorem next_bounds (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    let v' := update m v f
    let p := finish s.pools (materialize s f).master
    (v'.stockLo ≤ p.stock ∧ p.stock ≤ v'.stockHi) ∧
    (v'.nowLo ≤ p.current ∧ p.current ≤ v'.nowHi) ∧
    p.prior + nextPos used f ≤ capacity := by
  obtain ⟨_,_,lo,hi⟩ := bounds hq tr ok
  obtain ⟨debit,_,_⟩ := charges hq tr ok
  have origin := tr.origin
  have stock := tr.stock
  unfold Pools.stock at stock
  have limit : retainedLimit ≤ capacity := Nat.sub_le _ _
  simp only [update,finish,nextPos,Pools.stock,Master.seal,Frame.seal,materialize]
  simp only [materialize] at lo hi
  split <;> simp only <;> omega

theorem accepted (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    Accepted q s (materialize s f) e := by
  obtain ⟨moved,burn,fees,paid⟩ := charges hq tr ok
  have room := ok.room
  rw [tr.tip] at room
  have stock := tr.stock.2
  have order := ok.height.trans (congrArg nextHeight tr.tip)
  have post := ok.reserve
  have endBound := (next_bounds hq tr ok).1.2
  have cap := tr.origin
  have payout := ok.miner
  have award := ok.prover
  refine ⟨⟨order, ok.earned, ok.allowed, ?_, rfl, moved, burn, fees, paid, ?_, ?_⟩,
    (scan_facts hq ok.scan).2 (show f.batch.moved ≤ capacity by omega),
    ok.distinct, ok.fresh, rfl, rfl, rfl, ?_⟩
  · exact Nat.le_trans (Nat.add_le_add_right (Nat.add_le_add_right stock _) _) room
  · change s.pools.current + f.batch.moved + f.issue - f.batch.burn + f.batch.burn =
      s.pools.current + f.batch.moved + f.issue
    omega
  · exact Nat.le_trans (Nat.add_le_add_right endBound _) post
  · change value (f.miners ++ f.provers) + f.batch.burn = f.issue + f.batch.fee
    unfold value at *
    rw [total_append, Frame.issue]
    omega

theorem step (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e) :
    Tracks m (update m v f) (advance s (materialize s f)) (nextPos used f) := by
  obtain ⟨stock,now,origin⟩ := next_bounds hq tr ok
  refine ⟨step_sound hq tr.sound (accepted hq tr ok),?_,?_,?_,?_,?_⟩
  · rw [advance_pools]
    simp only [update,finish, Master.seal, materialize, Frame.seal]
    split <;> rfl
  · rw [advance_pools]; exact stock
  · rw [advance_pools]; exact now
  · rw [advance_pools]; exact origin
  · unfold update nextPos
    split
    · exact zero_rep m
    · exact extend_end tr.position (scan_facts hq ok.scan).1.priced

inductive Branch (m : Encoding F q) : View F → State → Nat → Nat → Nat → Prop
  | genesis : Branch m (start m) initial 0 0 0
  | append {v s n j losses f e} :
      Branch m v s n j losses → Admit m v s f e →
      Branch m (update m v f) (advance s (materialize s f)) (nextPos n f)
        (j + f.issue) (losses + f.batch.burn + expiry s.pools (materialize s f).master +
          reduction (materialize s f).master)

theorem history {j losses} (hq : 2^254 ≤ q) (path : Branch m v s used j losses) :
    Tracks m v s used ∧ j = s.pools.stock + losses ∧
    ∃ xs, Run q unrestricted initial xs s := by
  induction path with
  | genesis => exact ⟨started m,rfl,[],.start _⟩
  | @append v s n j losses f e _ ok ih =>
    obtain ⟨tr,sum,xs,run⟩ := ih
    have acc := accepted hq tr ok
    have delta := stock_identity acc.publicCheck
    change s.pools.stock + f.issue = _ + f.batch.burn + _ + _ at delta
    refine ⟨step hq tr ok, ?_, _, .extend run acc trivial⟩
    rw [advance_pools]
    omega

theorem conservation {j losses} (hq : 2^254 ≤ q) (path : Branch m v s used j losses) :
    s.outstanding ≤ s.pools.stock ∧ s.pools.stock ≤ v.stockHi ∧
    v.stockHi + miningReserve v.tip ≤ capacity ∧ j = s.pools.stock + losses ∧
    ∃ xs, Matched q xs s ∧ Accurate s (Xad.history xs) := by
  obtain ⟨tr,sum,xs,run⟩ := history hq path
  refine ⟨(backed tr.sound).1,tr.stock.2,?_,sum,xs,
    (matching_gate_iff hq).mpr run,history_accurate hq run⟩
  cases path with
  | genesis => change 0 + miningReserve 0 ≤ capacity; decide
  | @append v s n j losses f e _ ok =>
    have eq : (update m v f).tip = f.height := by
      unfold update
      split <;> rfl
    rw [eq]
    exact ok.reserve

theorem seal_reset (hq : 2^254 ≤ q) (tr : Tracks m v s used) (ok : Admit m v s f e)
    (cut : f.seal) :
    Tracks m ⟨f.height,min (newLow v f) retainedLimit,min (newHigh v f) retainedLimit,
      0,0,zeroEnd m⟩ (advance s (materialize s f)) 0 ∧
    (advance s (materialize s f)).olderMarks = s.recentMarks ++ f.tags ∧
    (advance s (materialize s f)).prior =
      roll (remainingNow s (materialize s f)) (materialize s f).master.created := by
  have sealedStep : (materialize s f).master.seal := cut
  constructor
  · simpa only [update,if_pos cut,nextPos] using step hq tr ok
  · simp only [advance,if_pos sealedStep]
    exact ⟨rfl,trivial⟩

end OrdinalSerial
