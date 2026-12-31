import Exposure.Example

/-! Payment witnesses for any assignment of the prior ring amounts. -/
namespace Renewal.Exposure.Selections
open Xad Families Example
open OrdinalSerial (materialize Frame)

def source (n : Nat → Nat) (i : Nat) := coin 0 i (n i)
def ring (n : Nat → Nat) := (List.range 16).map (source n)
def prior (n : Nat → Nat) := ring n ++ [coin 0 16 30000]
def parent (n : Nat → Nat) : State :=
  ⟨⟨2*period-2,value (prior n),current⟩,⟨prior n,prior n⟩,⟨now,now⟩,[],[]⟩

variable (n : Nat → Nat)

def pick (i : Nat) : Pick := ⟨ring n,source n i,(source n i).tag⟩
def out (d i : Nat) := coin 1 (7000000+d) (n i-2)
def spend (d i : Nat) : Payment := ⟨[pick n i],[],[out n d i],n i,2,0⟩
def payment (d i : Nat) :=
  frame (2*period-2+d) [spend n d i] (Availability.mint (period-2+d) 1)
def block (s : State) (d i : Nat) := materialize s (payment n d i)

variable {s : State} {z : Scan} {i j q : Nat}

theorem shape : (slots (pick n i)) = List.range 16 := by
  simp [slots,pick,ring,List.map_map,Function.comp_def,source,coin]

theorem record (hi : i < 16) : (pick n i).bound ∧ source n i ∈ prior n := by
  have inside : source n i ∈ ring n := List.mem_map.mpr ⟨i,List.mem_range.mpr hi,rfl⟩
  exact ⟨⟨inside,rfl⟩,List.mem_append.mpr (.inl inside)⟩

theorem private_step (hq : 2^254 ≤ q) (tr : Valid pivot z s)
    (same : s.prior.issued = prior n) (hi : i < 16) (size : 3 ≤ n i ∧ n i ≤ capacity)
    (fresh : (source n i).tag ∉ s.marks) (d) :
    Verified q z s (payment n d i) [sheet d] ∧
    Describes s (payment n d i).payments [sheet d] := by
  obtain ⟨link,issued⟩ := record n hi
  rw [← same] at issued
  have full : FullRow s.prior.issued (pick n i) := by
    refine ⟨by rw [shape,List.length_range],by rw [shape]; exact List.nodup_range _,?_⟩
    rw [same]
    exact fun _ h => List.mem_append.mpr (.inl h)
  have net : n i-2+2 = n i := by omega
  have proof : Local q s.prior.issued s.current.issued (spend n d i) := by
    refine ⟨?_,by simp [Bound,spend],?_,by simp [selected,spend],?_,by simp [selected,spend],
      ?_,by change 1 + 0 ≤ 64; decide,by change 1 ≤ 64; decide,by change 2 ≤ capacity; decide,
      size.2,rfl,?_⟩
    · intro a ha; rw [List.mem_singleton.mp ha]; exact link
    · intro c hc; rw [List.mem_singleton.mp hc]; exact issued
    · intro c hc; rw [List.mem_singleton.mp hc]; exact size.2
    · intro c hc; rw [List.mem_singleton.mp hc]; exact Nat.le_trans (Nat.sub_le _ _) size.2
    · change (n i+0+0)%q = (n i-2+0+2)%q
      rw [Nat.add_zero,Nat.add_zero,Nat.add_zero,net]
  have observed : (Renewal.row z.tape.prior.table (List.range 16)).Has (n i) := by
    rw [← shape n (i := i)]
    exact selected_slot tr.track.old.align (p := pick n i) ⟨issued,link,size.2⟩
  have bound : ((Example.row d).gross z.tape.prior.table).Has (n i) :=
    ⟨Nat.max_le.mpr ⟨observed.1,size.1⟩,observed.2⟩
  have info : Line z.tape.prior.table z.tape.now.table (spend n d i) (sheet d) :=
    ⟨rfl,rfl,rfl,rfl,bound.add (Range.point 0),.cons rfl (bound.sub (Range.point 2)) .nil⟩
  have desc := Describes.solo (a := pick n i) (c := out n d i) (x := n i) (fee := 2)
    full (by change 0 < n i-2; omega) (by decide) net
  rw [shape] at desc
  refine ⟨⟨single_report hq proof info rfl (by simp [spend,stamps]) ?_,?_⟩,desc⟩
  · intro tag mem; rw [List.mem_singleton.mp mem]; exact fresh
  · simp only [Frame.batch,payment,frame,one,members,List.append_nil,sheet]
    exact .cons (List.mem_range.mpr hi) bound .nil

def afterFirst (i : Nat) := advance (parent n) (block n (parent n) 1 i)
def afterPair (i j : Nat) := advance (afterFirst n i) (block n (afterFirst n i) 2 j)

theorem choices (hq : 2^254 ≤ q) (tr : Valid pivot z (parent n))
    (ok1 : Approved .strict pivot z (event 1) 0)
    (ok2 : Approved .strict pivot (next .strict pivot z (event 1)) (event 2) 0)
    (size : ∀ a, a < 16 → 3 ≤ n a ∧ n a ≤ capacity)
    (hi : i < 16) (hj : j < 16) (distinct : i ≠ j) :
    Describes (parent n) (payment n 1 i).payments [sheet 1] ∧
    Describes (afterFirst n i) (payment n 2 j).payments [sheet 2] ∧
    Run q unrestricted (parent n) [(block n (parent n) 1 i,0),(block n (afterFirst n i) 2 j,0)] (afterPair n i j) ∧
    Valid pivot (next .strict pivot (next .strict pivot z (event 1)) (event 2)) (afterPair n i j) := by
  obtain ⟨first,shape1⟩ := private_step n hq tr rfl hi (size i hi) (List.not_mem_nil _) 1
  obtain ⟨pass1,tr⟩ := step hq tr first ok1
  have openDay : ¬ (block n (parent n) 1 i).master.seal := by
    change ¬ (2*period-2+1)%period = 0; decide
  have same : (afterFirst n i).prior.issued = prior n := by
    rw [afterFirst,advance,if_neg openDay]; rfl
  have fresh : (source n j).tag ∉ (afterFirst n i).marks := by
    rw [afterFirst,advance,if_neg openDay]
    change Tag.serial (0*10000000+j) ∉ [Tag.serial (0*10000000+i)]
    simpa using Ne.symm distinct
  obtain ⟨second,shape2⟩ := private_step n hq tr same hj (size j hj) fresh 2
  obtain ⟨pass2,last⟩ := step hq tr second ok2
  exact ⟨shape1,shape2,.extend (.extend (.start _) pass1 trivial) pass2 trivial,last⟩

end Renewal.Exposure.Selections
