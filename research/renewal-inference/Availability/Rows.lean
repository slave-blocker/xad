import Availability.Initial

/-! A sequence of independent one-input renewals. Each ring covers
all sixteen old months. The first receipt is private. All remaining
sources are the 16,500-atom shares in issuance order, skipping the
one which funded the first split. -/
namespace Renewal.Availability
open Xad Families

def count := 5523399

def key (j : Nat) := if j = 0 then 0 else 16+j
def grossAt (x j : Nat) := if j = 0 then x else 16500
def source (x j : Nat) := coin 0 (key j) (grossAt x j)
def month (z : Nat) := if z = 0 then 15 else (z-16)/345600
def position (j i : Nat) := if month (key j) = i then key j else 16+345600*i
def refs (j : Nat) := (List.range 16).map (position j)
def readCoin (x i : Nat) := coin 0 i (if i = 0 then x else 16500)
def selection (x j : Nat) : Pick :=
  ⟨(refs j).map (readCoin x),source x j,.serial (key j)⟩

theorem key_strict {i j : Nat} (lt : i < j) : key i < key j := by
  unfold key; split <;> split <;> omega

theorem key_bound {j : Nat} (le : j ≤ count) : key j < 16*period := by
  unfold key count period at *
  split <;> omega

theorem same_month (j i : Nat) : month (position j i) = i := by
  unfold position
  split
  · assumption
  · unfold month; split <;> omega

theorem months (j : Nat) : (refs j).map month = List.range 16 := by
  simp [refs,List.map_map,Function.comp_def,same_month]

theorem full (j : Nat) : (refs j).length = 16 ∧ (refs j).Nodup := by
  refine ⟨by simp [refs],?_⟩
  apply distinct_of_map (f := month)
  rw [months]
  exact List.nodup_range _

theorem member_key {j : Nat} (le : j ≤ count) : key j ∈ refs j := by
  have cap := key_bound le
  have lim : month (key j) < 16 := by
    unfold month period at *
    split <;> omega
  exact List.mem_map.mpr ⟨_,List.mem_range.mpr lim,by simp [position]⟩

theorem bounds {j i : Nat} (le : j ≤ count) (mem : i ∈ refs j) :
    (i = 0 ∨ 16 ≤ i) ∧ i < 16*period := by
  obtain ⟨k,hk,rfl⟩ := List.mem_map.mp mem
  have hi := List.mem_range.mp hk
  unfold position
  split
  · exact ⟨by unfold key; split <;> omega,key_bound le⟩
  · unfold period; omega

theorem linked {x j : Nat} (le : j ≤ count) :
    (selection x j).bound ∧ slots (selection x j) = refs j := by
  have chosen : readCoin x (key j) = source x j := by
    unfold readCoin source key grossAt
    split <;> simp [show 16+j ≠ 0 by omega]
  refine ⟨⟨List.mem_map.mpr ⟨_,member_key le,chosen⟩,by simp [selection,source,coin]⟩,?_⟩
  simp [selection,slots,List.map_map,Function.comp_def,readCoin,coin]

theorem records {x j : Nat} {s : State} (inv : InventoryAt x s) (le : j ≤ count) :
    FullRow s.prior.issued (selection x j) := by
  refine ⟨by rw [(linked le).2]; exact (full j).1,
    by rw [(linked le).2]; exact (full j).2,?_⟩
  intro c hc
  obtain ⟨i,hi,rfl⟩ := List.mem_map.mp hc
  obtain ⟨zero | pos,lt⟩ := bounds le hi
  · rw [zero]; exact inv.payment
  · simp only [readCoin,if_neg (show i ≠ 0 by omega)]
    exact inv.shares i pos lt

def destination (j : Nat) := 6000000+j
def receipt (x j : Nat) := coin 1 (destination j) (grossAt x j-2)
def spend (x j : Nat) : Payment :=
  ⟨[selection x j],[],[receipt x j],grossAt x j,2,0⟩
def input (j : Nat) (offer : Option Nat := none) : RenewalInput :=
  ⟨refs j,destination j,2,offer⟩
def sheet (j : Nat) := Sheet.cross [input j]

structure Entry (q x j : Nat) (v : Tape) (s : State) : Prop where
  proof : Local q s.prior.issued s.current.issued (spend x j)
  line : Line v.prior.table v.now.table (spend x j) (sheet j)
  desc : Describes s [spend x j] [sheet j]
  ceiling : ((sheet j).imports v.prior.table).hi ≤ 16500

theorem facts {x j : Nat} {v : Tape} {s : State} (q : Nat)
    (lo : 3 ≤ x) (hi : x ≤ 16498) (inv : InventoryAt x s) (le : j ≤ count)
    (track : Tracks v s) (small : Narrow v.prior.table) : Entry q x j v s := by
  obtain ⟨link,slotsEq⟩ := linked (x := x) le
  have record := records inv le
  have issued := record.records link.1
  have inc : 3 ≤ grossAt x j := by unfold grossAt; split <;> omega
  have cap : grossAt x j ≤ capacity := by unfold grossAt capacity; split <;> omega
  have net : grossAt x j-2+2 = grossAt x j := by omega
  have bound : (row v.prior.table (refs j)).Has (grossAt x j) := by
    rw [← slotsEq]
    exact selected_slot track.old.align (p := selection x j) ⟨issued,link,cap⟩
  have amount : ((input j).gross v.prior.table).Has (grossAt x j) :=
    ⟨Nat.max_le.mpr ⟨bound.1,inc⟩,bound.2⟩
  refine ⟨?_,⟨rfl,rfl,rfl,rfl,amount.add (Range.point 0),
    .cons rfl (amount.sub (Range.point 2)) .nil⟩,?_,?_⟩
  · refine ⟨?_,by simp [Bound,spend],?_,by simp [selected,spend],?_,
      by simp [selected,spend],?_,by change 1 + 0 ≤ 64; decide,by change 1 ≤ 64; decide,by change 2 ≤ capacity; decide,cap,rfl,?_⟩
    · intro a ha; rw [List.mem_singleton.mp ha]; exact link
    · intro a ha; rw [List.mem_singleton.mp ha]; exact issued
    · intro a ha; rw [List.mem_singleton.mp ha]; exact cap
    · intro a ha; rw [List.mem_singleton.mp ha]; exact Nat.le_trans (Nat.sub_le _ _) cap
    · change (grossAt x j+0+0)%q = (grossAt x j-2+0+2)%q
      rw [Nat.add_zero,Nat.add_zero,Nat.add_zero,net]
  · have one := Describes.solo (a := selection x j) (c := receipt x j)
      (x := grossAt x j) (fee := 2) record (by change 0 < grossAt x j-2; omega)
      (by decide) net
    rw [slotsEq] at one
    exact one
  · exact narrow_row small (ids := refs j) (fun _ h => (bounds le h).2)

end Renewal.Availability
