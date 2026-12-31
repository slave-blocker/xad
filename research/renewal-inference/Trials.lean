import Exposure.Hidden
import Recovery
import Recurring
import Fixtures
import Column
import Offsets
import Payable
import Ceiling

/-! Executable cross-checks. Output is compared to the standalone
integer implementation by tests.py. -/
open Xad Renewal Renewal.Fixtures

def bounds (r : Range) := s!"{r.lo} {r.hi}"

def tag (u : Fast.State) :=
  s!"{u.tip} {bounds u.stock} {bounds u.current} {u.prior.left} {u.now.left} {bounds u.dust}"

def trial (label : String) (v : Tape) (b : Notice) (e : Nat) : IO Unit := do
  let mut result := label
  let old := Fast.compact v
  let g := gross v b
  unless g == Fast.gross old b do throw <| IO.userError s!"{label} gross mismatch"
  result := result ++ s!" {bounds g} {bounds (expiryEstimate v b)} {bounds (reductionEstimate v b)}"
  for p in [Policy.strict, Policy.receipts] do
    let a := (check p v b e).map (tag ∘ Fast.compact)
    let z := (Fast.check p old b e).map tag
    unless a == z do throw <| IO.userError s!"{label} fast mismatch"
    result := result ++ " " ++ (a.getD "reject")
  IO.println result

def runCases : IO Unit := do
  trial "first" prior0 first 0
  trial "priced" (pressure 0) (lastSolo none) 0
  trial "crossing" (pressure 10) (lastSolo none) 0
  trial "quote" (pressure 10) (lastSolo (some 10)) 0
  trial "cleared" (pressure 10) clearing 0
  trial "split_merge_burn" ordinaryParent ordinary 20
  trial "wrong_entitlement" ordinaryParent ordinary 0
  trial "overspend_award" upfront registered 20
  trial "exact_award" (margin 20) registered 20
  trial "wrong_reward" (pressure 10) (corrupt (lastSolo (some 10))) 0
  trial "wrap" rollover nextMaster 0
  trial "out_of_order" ordinaryParent nextMaster 0

def checkPaths : IO Unit := do
  let firstBlock : Notice := ⟨1,[],awards 264000 0,[],0⟩
  let second : Notice := ⟨2,[.standard [ring.map (100+·)] [20,21] 1 0],awards 264000 1,[],0⟩
  let prefixLog := [(firstBlock,0)]
  let suffix := [(second,0)]
  let some w := replay .strict start prefixLog | throw <| IO.userError "bad prefix"
  let some full := replay .strict start (prefixLog ++ suffix) | throw <| IO.userError "bad log"
  let some short := Fast.replay .strict (Fast.compact w) suffix | throw <| IO.userError "bad resume"
  unless tag (Fast.compact full) == tag short do throw <| IO.userError "resume mismatch"
  unless (Fast.get short.now.rows 20) == (Range.mk 0 16499) do
    throw <| IO.userError "split propagation mismatch"
  unless (Fast.replay .strict short suffix).isNone do throw <| IO.userError "duplicate height"
  let collision := [Record.mk 1 ⟨20,30⟩,⟨1,⟨2,3⟩⟩,⟨2,⟨4,6⟩⟩]
  unless Fast.get (Fast.index collision) 1 == (Range.mk 2 30) do
    throw <| IO.userError "duplicate-key hull"
  let fullAmount := cost ⟨0,capacity⟩ (retainedLimit + 1)
  IO.println s!"resume {tag short} {fullAmount}"

def testOffsets : IO Unit := do
  let slots := List.range 16
  let t : Table := slots.map fun i => ⟨i,⟨16000*i+15950,16000*(i+1)⟩⟩
  let g := retainedLimit+11052329
  let missing := t.drop 1
  let repeated := Record.mk 0 ⟨0,0⟩ :: t
  let cuts := slots.map fun i => toString ((Offsets.forSlot g t i).getD capacity)
  let flags := [Offsets.ready g t slots,Offsets.ready g missing slots,
    Offsets.ready g repeated slots,Offsets.ready g t (slots.drop 1),
    Offsets.ready g t (0 :: slots),Offsets.ready retainedLimit repeated slots]
  IO.println ("deductions " ++ String.intercalate " " (cuts ++ flags.map toString))

def payable : IO Unit := do
  let slots := List.range 16
  let t : Table := slots.map fun i => ⟨i,⟨0,16502⟩⟩
  let g := retainedLimit+11052329
  let flags := [Offsets.ready g t slots, Payable.ready g 2 (capacity+2) t slots,
    Payable.ready (g+1) 2 (capacity+2) t slots,Payable.ready (g+1) 2 16499 t slots,
    Payable.ready g 2 (capacity+2) (t.drop 1) slots]
  IO.println ("payable " ++ String.intercalate " " (flags.map toString))

def overlap (label : String) (z : Exposure.Scan) : IO Unit := do
  let b := Exposure.Example.event 2
  let p := Exposure.Example.pivot
  let old := gross z.tape b
  let new := Exposure.estimate p z.book z.tape b
  let before := (check .strict z.tape b 0).isSome
  let after := (Exposure.check .strict p z b 0).isSome
  IO.println s!"{label} {bounds old} {bounds new} {before} {after}"

def availability : IO Unit := do
  let n := Availability.count
  let d := Availability.completed
  IO.println s!"calendar {n} {period+d+1} {2*period} {period-d}"
  let a := retainedLimit - miningReserve period
  let b := retainedLimit - miningReserve (2*period)
  IO.println s!"headroom {a} {b} {b-maxProver}"
  for x in [3,3637,3638,16498] do
    let g := period*264000 + Availability.paid x n + 16500
    IO.println s!"edge{x} {g} {g-retainedLimit} {cutAmount g 16498}"
  overlap "overlap" Exposure.Example.mid
  overlap "hidden" Exposure.Hidden.mid

def reserveChecks : IO Unit := do
  for k in List.range 12 do
    let v := Recurring.before k
    let b := Families.renewNotice k
    let some w := Reservation.check v b 0 | throw <| IO.userError s!"closing {k}"
    IO.println s!"close{k} {b.height} {v.pools.prior} {Reservation.reserved v b} {w.pools.prior} {(lookup 0 w.prior.table).hi}"
  let parentAt := fun gap =>
    let t := pressure gap
    Reservation.Book.mk ⟨t.tip,160,t.current.hi⟩ false t.prior t.now
  let v := parentAt 20
  let b := lastSolo none
  let short := { v with prior := ⟨v.prior.table.drop 1,15⟩ }
  let repeated := { v with prior := ⟨v.prior.table ++ v.prior.table,32⟩ }
  let changed := fun a => { b with sheets := [.cross [a]] }
  let same := changed { rider 0 none with ring := 1 :: ring.drop 1 }
  let costly := changed { rider 0 none with fee := 20 }
  let costly := { costly with miner := awards 6000 20 }
  let flags := [(parentAt 19,b),(v,b),(parentAt 21,b),(v,lastSolo (some 20)),
    (short,b),(repeated,b),(v,same),(v,costly),(v,corrupt b)]
  IO.println ("reserveGuard " ++ String.intercalate " " (flags.map fun (p,z) =>
    toString (Reservation.check p z 0).isSome))
  let p : Reservation.Book :=
    ⟨⟨2*period,40000,0⟩,false,⟨user 16 ⟨3,200⟩,16⟩,vacant⟩
  let pair : Notice := ⟨2*period+1,
    [.cross [rider 0 none],.cross [{ rider 1 none with fee := 5 }]],awards 6000 7,[],0⟩
  let some w := Reservation.check p pair 0 | throw <| IO.userError "independent solos"
  let output := fun k => (lookup k w.now.table).hi
  IO.println s!"reservePair {Reservation.reserved p pair} {w.pools.prior} {w.pools.current} {w.prior.left} {output 200} {output 201} {w.active}"
  let t : Table := ring.map fun i => ⟨i,⟨0,16500+i*i⟩⟩
  let markers := [Tag.serial 4,Tag.serial 6]
  let packets : List (Option Coin) :=
    [some ⟨1,.serial 4,200⟩,none,some ⟨2,.serial 5,98⟩,some ⟨3,.serial 6,185⟩,some ⟨4,.serial 7,365⟩]
  for g in [retainedLimit-1,retainedLimit,retainedLimit+1,retainedLimit+11052330,capacity] do
    let r := (row (t.map (price g)) ring).hi
    let coins := Recovery.restore id packets markers g
    let restored := String.intercalate " " (coins.map fun c => s!"{c.slot} {c.atoms}")
    IO.println s!"restore{g} {r} {restored}"

def main : IO Unit := do
  reserveChecks
  availability
  runCases
  checkPaths
  testOffsets
  payable
  let rates := [retainedLimit,retainedLimit+1,retainedLimit+11052329,retainedLimit+11052330,capacity]
  IO.println ("ceilings " ++ String.intercalate " " (rates.map fun g => toString (Ceiling.limit g)))
  for n in [1,2,7,72,73,74,75,92,100,9998,16382,16500,32766,retainedLimit+1,capacity] do
    let ds := Uniform.schedule n
    let (rem, digits) := Uniform.greedy ds (n-1)
    unless rem == 0 && total Digit.term digits == n-1 do
      throw <| IO.userError s!"greedy {n}"
    let pairs := String.intercalate "," (ds.map fun p => s!"{p.top}*{p.weight}")
    IO.println s!"width {n} {Uniform.actual n false} {Uniform.actual n true} {pairs}"
