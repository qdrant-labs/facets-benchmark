import FacetsCore.Funs
import Proofs.RealGraph
import Mathlib.Data.Finset.Card
set_option linter.unusedTactic false
open Aeneas Aeneas.Std Result facets_core

/-!
# Design C on the real data: at least 54 fields, and the DSATUR code gives exactly 70

The conflict graph of the real data comes from `facets_bench lean-graph` (file `RealGraph.lean`).
That step reads the products with hash maps. It is tested, not verified.
Everything after it is checked here:

* `lower_bound`: any assignment of names to fields that keeps the names of one path apart uses
  at least 54 fields. (54 names are in the list of one path, so they all need their own field.)
* `dsatur_real`: the Lean translation of `coloring::color_dsatur` (made by Charon and Aeneas)
  run on that graph succeeds, gives a valid assignment, and uses exactly 70 fields.
* `between_54_and_70`: so the best possible number is between 54 and 70.

The run of the code in `dsatur_real` is a computation of 407 names, too large for the kernel,
so it uses `native_decide`. That adds the axiom `Lean.ofReduceBool` (trust in the Lean compiler).
-/

namespace Proofs

/-- A list this short is a valid `Vec` length on every platform. -/
theorem small_le_usize (n : Nat) (h : n ≤ 4294967295) : n ≤ Usize.max := by
  rcases Usize.bounds_eq with e | e <;> rw [e] <;> scalar_tac

/-- A `Vec` from a list. The list is always short here. -/
def mkVec {α : Type} (l : List α) : alloc.vec.Vec α :=
  if h : l.length ≤ Usize.max then alloc.vec.Vec.from l h else alloc.vec.Vec.new α

/-- The number of names. -/
def size : Nat := RealGraph.names.length

/-- One row of the table of the graph: entry `b` is true when `b` is in the list. -/
def tableRow (adj : List Nat) : List Bool := (List.range size).map fun b => decide (b ∈ adj)

/-- The input of `color_dsatur`: the square table of the real graph. -/
def realTable : alloc.vec.Vec (alloc.vec.Vec Bool) :=
  mkVec (RealGraph.adjacent.map fun adj => mkVec (tableRow adj))

/-! ## What a valid assignment is -/

/-- Names `a` and `b` that are in the list of one path never have the same field. -/
def Proper (adj : List (List Nat)) (field : Nat → Nat) : Prop :=
  ∀ a b, a < adj.length → b ∈ adj[a]! → field a ≠ field b

/-- A check that a list of fields is valid. -/
def properB (adj : List (List Nat)) (fields : List Nat) : Bool :=
  (List.range adj.length).all fun a => (adj[a]!).all fun b => fields[a]! != fields[b]!

theorem properB_sound (adj : List (List Nat)) (fields : List Nat)
    (h : properB adj fields = true) : Proper adj (fun a => fields[a]!) := by
  intro a b ha hb
  simp only [properB, List.all_eq_true, List.mem_range, bne_iff_ne, ne_eq] at h
  exact h a ha b hb

/-! ## The lower bound -/

/-- The names of the longest path list all meet each other. -/
def cliqueB (adj : List (List Nat)) (group : List Nat) : Bool :=
  group.all fun a => group.all fun b => a == b || b ∈ adj[a]!

theorem clique_ok : cliqueB RealGraph.adjacent RealGraph.largestGroup = true := by decide +kernel

theorem group_nodup : RealGraph.largestGroup.Nodup := by decide +kernel

theorem group_length : RealGraph.largestGroup.length = 54 := by decide +kernel

theorem group_in_range : ∀ a ∈ RealGraph.largestGroup, a < RealGraph.adjacent.length := by
  decide +kernel

/-- No assignment can use fewer than 54 fields. -/
theorem lower_bound (field : Nat → Nat) (hp : Proper RealGraph.adjacent field) :
    54 ≤ ((Finset.range size).image field).card := by
  have hclique := clique_ok
  simp only [cliqueB, List.all_eq_true, Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq] at hclique
  have hsize : size = RealGraph.adjacent.length := by decide +kernel
  have hinj : Set.InjOn field (RealGraph.largestGroup.toFinset : Set Nat) := by
    intro a ha b hb hab
    simp only [Finset.mem_coe, List.mem_toFinset] at ha hb
    by_contra hne
    rcases hclique a ha b hb with h | h
    · exact hne h
    · exact hp a b (group_in_range a ha) h hab
  have hsub : (RealGraph.largestGroup.toFinset).image field ⊆ (Finset.range size).image field := by
    intro y hy
    simp only [Finset.mem_image, List.mem_toFinset] at hy ⊢
    obtain ⟨a, ha, rfl⟩ := hy
    exact ⟨a, by simpa [hsize] using group_in_range a ha, rfl⟩
  have hcard : (RealGraph.largestGroup.toFinset.image field).card = 54 := by
    rw [Finset.card_image_of_injOn hinj, List.toFinset_card_of_nodup group_nodup, group_length]
  calc 54 = _ := hcard.symm
    _ ≤ _ := Finset.card_le_card hsub

/-! ## The DSATUR code on the real graph -/

/-- Runs the translated Rust code and checks what it gave: a valid assignment that uses
exactly the fields 0 to 69, and `count` is 70. -/
def dsaturCheck : Bool :=
  match (coloring.color_dsatur realTable).match with
  | MatchResult.ok c =>
    let fields := c.colors.val.map (·.val)
    properB RealGraph.adjacent fields
      && fields.length == size
      && c.count.val == 70
      && fields.all (· < 70)
      && (List.range 70).all (fields.contains ·)
  | _ => false

theorem dsatur_check : dsaturCheck = true := by native_decide

/-- The Rust function `color_dsatur` succeeds on the real graph. Its result is a valid
assignment of the 407 names, and it uses exactly 70 fields. -/
theorem dsatur_real :
    ∃ c, coloring.color_dsatur realTable = ok c ∧
      c.count.val = 70 ∧
      c.colors.val.length = size ∧
      Proper RealGraph.adjacent (fun a => (c.colors.val.map (·.val))[a]!) ∧
      (∀ a, a < size → (c.colors.val.map (·.val))[a]! < 70) ∧
      (∀ f < 70, ∃ a < size, (c.colors.val.map (·.val))[a]! = f) := by
  have h := dsatur_check
  unfold dsaturCheck at h
  split at h
  · rename_i c hc
    refine ⟨c, Result.match.isOk.mp hc, ?_⟩
    simp only [Bool.and_eq_true, beq_iff_eq, List.all_eq_true, List.mem_range,
      List.contains_iff_mem, decide_eq_true_eq] at h
    obtain ⟨⟨⟨⟨hp, hlen⟩, hcount⟩, hlt⟩, hall⟩ := h
    have hlen' : (c.colors.val.map (·.val)).length = size := by simpa using hlen
    set fields := c.colors.val.map (·.val) with hfields
    have hget : ∀ a (ha : a < size), fields[a]! = fields[a]'(by omega) := fun a ha =>
      getElem!_pos fields a (by omega)
    refine ⟨hcount, by rw [← List.length_map (f := fun x : Usize => x.val)]; exact hlen', properB_sound _ _ hp, ?_, ?_⟩
    · intro a ha
      rw [hget a ha]
      exact hlt _ (List.getElem_mem _)
    · intro f hf
      obtain ⟨i, hi, hif⟩ := List.mem_iff_getElem.mp (hall f hf)
      refine ⟨i, by omega, ?_⟩
      rw [hget i (by omega)]
      exact hif
  · simp at h

/-- The answer: no assignment uses fewer than 54 fields, and the DSATUR code uses 70.
So the fewest fields possible is a number from 54 to 70. -/
theorem between_54_and_70 :
    (∀ field : Nat → Nat, Proper RealGraph.adjacent field →
        54 ≤ ((Finset.range size).image field).card) ∧
    (∃ c, coloring.color_dsatur realTable = ok c ∧ c.count.val = 70 ∧
        Proper RealGraph.adjacent (fun a => (c.colors.val.map (·.val))[a]!)) := by
  refine ⟨lower_bound, ?_⟩
  obtain ⟨c, hc, h70, _, hp, _⟩ := dsatur_real
  exact ⟨c, hc, h70, hp⟩

end Proofs
