import Capacity.Outlook
import Capacity.Pressure

/-! Small deterministic fixtures compared by Capacity/check.py. -/
open Xad Renewal Renewal.Capacity

def gates : IO Unit := do
  for height in [period+1,2*period-1,2*period,2*period+1,3*period+1,7*period] do
    for prior in [0,150,200,retainedLimit] do
      for locked in [0,50,201] do
        for mature in [none,some 0,some 120,some 150,some 200] do
          for active in [false,true] do
            for carry in [0,retainedLimit-period*subsidy height-150,retainedLimit] do
              for award in [0,20] do
                let c : Context := ⟨prior,locked,mature,carry,height,award,active⟩
                let mut bits := 0
                for charge in [0,1,100,120,121,130,131,150,151,200,c.room,c.room+1] do
                  bits := bits*2 + (c.accept charge).toNat
                let m := (mature.map toString).getD "-"
                IO.println s!"gate {height} {prior} {locked} {m} {active.toNat} {carry} {award} {c.room} {bits}"

def catalogTest (a b g real : Nat) : Roster :=
  let ids := List.range (a+b)
  let t := ids.map fun i =>
    Record.mk (i + 1) ⟨1, if i%11 = 9 then 200 else if i%11 = 4 then 151 else 120⟩
  ⟨g,⟨0,⟨1,real⟩⟩::t,0,(ids.take a).map (·+1),(ids.drop a).map (·+1),a+b+1,2⟩

def draws : IO Unit := do
  for a in List.range 19 do
    for b in [0,1,3,7,10,14,15,16] do
      for g in [0,retainedLimit+1,capacity] do
        for real in [120,151,200] do
          let r := catalogTest a b g real
          let price := r.numerator 150
          IO.println s!"draw {a} {b} {g} {real} {r.first} {r.fallback} {price} {r.denominator}"
  for bad in [0,1,10,50,100,985,986,1000] do
    IO.println s!"large {bad} {choose (1000-bad) 15} {choose 1000 15} {Cases.missed 1000 bad}"

open Branching in
def trees : IO Unit := do
  for i in List.range 4125 do
    let n := i+1
    let maxSum := Tree.maximum n 16500
    if n ≤ 128 || [1023,1024,1025,4095,4096,4097,4125].contains n then
      let shape := Tree.balanced n
      IO.println s!"shape {n} {shape.leaves} {shape.depthSum}"
    IO.println s!"tree {n} {maxSum}"
  for ys in [Pressure.sixteen,Pressure.thirtyTwo] do
    IO.println s!"equal {ys.length} {money ys} {limits ys} {gap ys}"

open Branching in
def transfers : IO Unit := do
  let mut live := [Claim.mk 8000000 9000000]
  let mut all : Flow := ⟨0,0,0,0⟩
  for i in List.range 320 do
    let n := if live.length ≥ 2 && i%4 ≥ 2 then 2 else 1
    let fee := i%7 + 1
    let spent := live.take n
    let net := money spent - fee
    let received := if i%4 = 0 || i%4 = 2 then [net/2,net-net/2] else [net]
    let independent := min capacity (limits spent - fee)
    let upper := match i%3 with
      | 0 => min capacity (independent + i*500)
      | 1 => net + (independent-net)/2
      | _ => independent
    let t : Transfer := ⟨spent,received,fee,upper⟩
    live := t.issued ++ live.drop n
    all := all.plus t.flow
    IO.println s!"move {i} {money live} {limits live} {gap live} {all.fees} {all.wider} {all.tighter} {all.copied}"

open Million Rollover Reservation in
def largeBalance : IO Unit := do
  for k in List.range 12 do
    let w := before k
    let b := notice k
    let closed := post w b
    let h := header w b
    let seen := (candidates (catalog k) (List.range 16) 10000).length
    let wide := (candidates (broad k) (List.range 16) 10000).length
    let bound := (lookup 0 closed.prior.table).hi
    IO.println s!"million {k} {b.height} {w.pools.prior} {h.moved} {h.created} {bound} {seen} {wide}"
  for i in List.range 65 do
    let charges := (List.range i).map fun j =>
      Hop.mk (2 + (17*j+11)%9) (10000000000+(j*32971)%117083) 20000000000
    IO.println s!"path {i} {total Hop.fee charges} {peak charges} {lastLimit million charges}"

open Outlook Reservation in
def outlook : IO Unit := do
  for h in [period,2*period,3*period,7*period] do
    for i in List.range 61 do
      let tip := if i == 0 then h else nextHeight h + i - 1
      let atHeight := nextHeight tip
      let credit := i * subsidy atHeight
      let old := 15000000000
      let held := (59-i) * subsidy h
      let w : Book := ⟨⟨tip,old,credit⟩,false,vacant,vacant⟩
      let b : Notice := ⟨atHeight,[],[],[],0⟩
      let room := (snapshot w b held (some (old-held))).room
      IO.println s!"release {h} {i} {tip} {room} {best w}"
  let a := unlucky.numerator Million.initial
  let b := unlucky.denominator
  let before := best sharedBook
  let charge := reserved sharedBook nextMaster
  IO.println s!"siblings {a} {b} {before} {charge} {best depleted}"

def main : IO Unit := do
  gates
  draws
  trees
  transfers
  largeBalance
  outlook
