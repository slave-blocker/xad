import Fast
import FixedOffers

/-! Compact numerical stress fixtures. Large balances are grouped into
32 anonymous records. These parent states are arithmetic test inputs,
not assertions of historical reachability or signatures. -/
namespace Renewal.Fixtures
open Xad

def ring := List.range 16
def user (n : Nat) (span : Range) : Table := (List.range n).map (fun i => ⟨i,span⟩)

def shares (total : Nat) : Table :=
  (List.range 32).map fun i =>
    ⟨i,.exact (total/32 + if i < total%32 then 1 else 0)⟩

def parent (h amt old : Nat) (t : Table) : Tape :=
  ⟨h-1,.exact (amt+old),.exact amt,⟨t,t.length⟩,⟨shares amt,32⟩,.exact 0⟩

def pressure (gap : Nat) :=
  parent (3*period) (retainedLimit-6000-gap) 160 (user 16 ⟨3,20⟩)

def awards (sub extra : Nat) : List Award :=
  (List.range 16).map (fun i => ⟨100+i,sub/16 + (if i = 0 then extra else 0)⟩)

def rider (i : Nat) (offer : Option Nat) : RenewalInput := ⟨ring,200+i,2,offer⟩

def lastSolo (offer : Option Nat) : Notice :=
  ⟨3*period,[.cross [rider 0 offer]],awards 6000 2,[],0⟩

def clearing : Notice :=
  ⟨3*period,(List.range 16).map (fun i => .cross [rider i none]),awards 6000 32,[],0⟩

def ordinaryParent :=
  parent (3*period) ((period-1)*6000) 800 (user 80 ⟨3,20⟩)

def ordinary : Notice :=
  ⟨3*period,[.standard [ring,List.range' 16 16] [120,121] 3 1,
    .standard [ring] [122] 1 0],awards 6000 3,[⟨300,20⟩],20⟩

def prior0 :=
  parent (2*period) (91238400000-264000) 91238400000
    (user 16 ⟨1,16499⟩ ++ [⟨16,.exact (91238400000-16*10000)⟩])

def first : Notice := ⟨2*period,[.cross [rider 0 none]],awards 264000 2,[],0⟩

def corrupt (b : Notice) := { b with miner := awards 6000 3 }

def margin (room : Nat) : Tape :=
  let now := 6000 + maxProver - room
  ⟨2*period+1,.exact (retainedLimit + now),.exact now,
    ⟨shares retainedLimit,32⟩,⟨shares now,32⟩,.exact 0⟩

def upfront := margin 19

def registered := { ordinary with height := 2*period+2 }

def rollover : Tape := ⟨7*period,.exact 800,.exact 0,ordinaryParent.prior,vacant,.exact 0⟩
def nextMaster : Notice := ⟨3*period+1,[],awards 6000 0,[],0⟩

theorem quote_amount :
    room (pressure 10) = 10 ∧ Offer.limit ⟨0,1⟩ (pressure 10) = 10 := by decide

theorem simultaneous : total Sheet.old clearing.sheets = 16 ∧
    total Sheet.fee clearing.sheets = 32 := by decide

theorem award_before_burn : ¬ Audit .strict upfront registered 20 := by
  rintro ⟨_,_,_,room,_⟩
  have no : ¬ upfront.stock.hi + miningReserve upfront.tip + registered.extra ≤ capacity :=
    by decide
  exact no room

theorem wrong_reward : ¬ Audit .strict (pressure 10) (corrupt (lastSolo (some 10))) 0 := by
  rintro ⟨_,_,_,_,reward,_⟩
  have no : let b := corrupt (lastSolo (some 10))
            total Award.atoms b.miner + b.burn ≠ subsidy b.height + b.fees := by decide
  exact no reward

end Renewal.Fixtures
