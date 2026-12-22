import FacetsCore.Funs
set_option linter.unusedTactic false
open Aeneas Aeneas.Std Result facets_core

namespace Proofs

/-- The numbers of a list of bytes. -/
def nums (l : List U8) : List Nat := l.map (·.val)

/-- A byte that Qdrant accepts in a key: a letter, a digit or '-'. -/
def Safe (b : Nat) : Prop := (48 ≤ b ∧ b ≤ 57) ∨ (65 ≤ b ∧ b ≤ 90) ∨ (97 ≤ b ∧ b ≤ 122) ∨ b = 45

instance (b : Nat) : Decidable (Safe b) := by unfold Safe; infer_instance

/-- What one byte becomes: itself, or '_' and its three digits. -/
def encode (b : Nat) : List Nat :=
  if Safe b then [b] else [95, 48 + b / 100, 48 + (b / 10) % 10, 48 + b % 10]

/-- What a whole name becomes. -/
def encodeAll : List Nat → List Nat
  | [] => []
  | b :: bs => encode b ++ encodeAll bs

/-- `is_safe` says true exactly for the safe bytes. -/
@[step]
theorem is_safe.spec (b : U8) : naming.is_safe b ⦃ r => (r = true ↔ Safe b.val) ⦄ := by
  unfold naming.is_safe
  have h45 : (b = 45#u8) ↔ b.val = 45 := by
    constructor
    · intro h; subst h; rfl
    · intro h; apply UScalar.eq_of_val_eq; simpa using h
  by_cases h1 : 48 ≤ b.val <;> by_cases h2 : b.val ≤ 57 <;> by_cases h3 : 65 ≤ b.val <;>
    by_cases h4 : b.val ≤ 90 <;> by_cases h5 : 97 ≤ b.val <;> by_cases h6 : b.val ≤ 122 <;>
    simp [Safe, h1, h2, h3, h4, h5, h6, h45] 

/-- The rest of the name starts with the byte at position `i`. -/
theorem drop_cons_nums (nm : Slice U8) (i : Usize) (h : i.val < nm.length) :
    (nums nm.val).drop i.val = (nm.val[i.val]'(by simpa [Slice.length] using h)).val
      :: (nums nm.val).drop (i.val + 1) := by
  have hlt : i.val < (nums nm.val).length := by simpa [nums, Slice.length] using h
  rw [List.drop_eq_getElem_cons hlt]
  simp [nums]

/-- Step 1: the loop appends the encoding of the rest of the name. -/
@[step]
theorem escape_bytes_loop.spec (nm : Slice U8) (out : alloc.vec.Vec U8) (i : Usize)
    (hi : i.val ≤ nm.length)
    (hcap : out.length + 4 * (nm.length - i.val) ≤ Usize.max) :
    naming.escape_bytes_loop nm out i ⦃ res =>
      nums res.val = nums out.val ++ encodeAll ((nums nm.val).drop i.val) ⦄ := by
  unfold naming.escape_bytes_loop
  step*
  · by_cases hb : b = true
    · simp only [hb, ite_true]
      step*
      · simp [alloc.vec.Vec.length, out1_post] at *
        scalar_tac
      · have hlt : i.val < nm.length := by scalar_tac
        subst byte_post
        have hs := b_post.mp hb
        rw [res_post, out1_post, i2_post, drop_cons_nums nm i hlt]
        simp [nums, encodeAll, encode, hs]
    · have hb' : b = false := by simpa using hb
      subst hb'
      simp only [Bool.false_eq_true, ite_false]
      step*
      all_goals first | scalar_tac | (simp [alloc.vec.Vec.length, *] at *; scalar_tac) | skip
      have hlt : i.val < nm.length := by scalar_tac
      subst byte_post
      rw [res_post, i2_post, drop_cons_nums nm i hlt]
      simp_all [nums, encodeAll, encode]
  · have h1 : nm.length ≤ i.val := by scalar_tac
    have h2 : List.drop i.val (nums nm.val) = [] := by
      apply List.drop_of_length_le
      simpa [nums, Slice.length] using h1
    simp [h2, encodeAll]
termination_by nm.length - i.val
decreasing_by
  all_goals scalar_tac

/-- Step 2: the whole function. Its output is the encoding of the whole name. -/
theorem escape_bytes.spec (nm : Slice U8) (h : 4 * nm.length ≤ Usize.max) :
    naming.escape_bytes nm ⦃ out => nums out.val = encodeAll (nums nm.val) ⦄ := by
  unfold naming.escape_bytes
  step*
  simpa [nums] using out_post

/-! ## Plain Lean facts about the code -/

theorem encode_ne_nil (b : Nat) : encode b ≠ [] := by
  unfold encode
  split <;> simp

/-- No encoding is the start of another one, and different bytes give different encodings. -/
theorem encode_prefix (a b : Nat) (X Y : List Nat) (ha : a < 256) (hb : b < 256)
    (h : encode a ++ X = encode b ++ Y) : a = b ∧ X = Y := by
  unfold encode at h
  by_cases sa : Safe a <;> by_cases sb : Safe b <;> simp [sa, sb] at h
  · exact ⟨h.1, h.2⟩
  · unfold Safe at sa; omega
  · unfold Safe at sb; omega
  · obtain ⟨h1, h2, h3, h4⟩ := h
    refine ⟨by omega, h4⟩

/-- Two different names never give the same encoding. -/
theorem encodeAll_injective : ∀ (l1 l2 : List Nat),
    (∀ x ∈ l1, x < 256) → (∀ x ∈ l2, x < 256) → encodeAll l1 = encodeAll l2 → l1 = l2
  | [], [], _, _, _ => rfl
  | [], b :: ys, _, _, h => by
      simp [encodeAll] at h
      exact absurd h.1 (encode_ne_nil b)
  | a :: xs, [], _, _, h => by
      simp [encodeAll] at h
      exact absurd h.1 (encode_ne_nil a)
  | a :: xs, b :: ys, ha, hb, h => by
      simp only [encodeAll] at h
      have hab := encode_prefix a b _ _ (ha a (by simp)) (hb b (by simp)) h
      have htail := encodeAll_injective xs ys (fun x hx => ha x (by simp [hx]))
        (fun x hx => hb x (by simp [hx])) hab.2
      rw [hab.1, htail]

/-- Every byte of an encoding is a letter, a digit, '-' or '_'. -/
def Allowed (b : Nat) : Prop := Safe b ∨ b = 95

theorem encodeAll_allowed : ∀ (l : List Nat), (∀ x ∈ l, x < 256) →
    ∀ y ∈ encodeAll l, Allowed y
  | [], _ => by simp [encodeAll]
  | b :: bs, hl => by
      intro y hy
      simp only [encodeAll, List.mem_append] at hy
      rcases hy with hy | hy
      · have hb := hl b (by simp)
        unfold encode at hy
        by_cases sb : Safe b
        · simp [sb] at hy; subst hy; exact Or.inl sb
        · simp [sb] at hy
          unfold Allowed Safe
          omega
      · exact encodeAll_allowed bs (fun x hx => hl x (by simp [hx])) y hy

theorem nums_lt (l : List U8) : ∀ x ∈ nums l, x < 256 := by
  intro x hx
  simp only [nums, List.mem_map] at hx
  obtain ⟨u, _, rfl⟩ := hx
  have := u.hBounds
  simp at this
  omega

/-! ## The two results we want -/

/-- Field names never collide: two names with the same escaped form are the same name. -/
theorem escape_bytes_no_collision (a b : Slice U8)
    (ha : 4 * a.length ≤ Usize.max) (hb : 4 * b.length ≤ Usize.max)
    (ea eb : alloc.vec.Vec U8)
    (hea : naming.escape_bytes a = ok ea) (heb : naming.escape_bytes b = ok eb)
    (heq : ea.val = eb.val) : a.val = b.val := by
  have h1 := escape_bytes.spec a ha
  have h2 := escape_bytes.spec b hb
  rw [hea] at h1
  rw [heb] at h2
  have h1' : nums ea.val = encodeAll (nums a.val) := by
    rw [WP.spec_ok] at h1; exact h1
  have h2' : nums eb.val = encodeAll (nums b.val) := by
    rw [WP.spec_ok] at h2; exact h2
  have hnums : nums a.val = nums b.val :=
    encodeAll_injective _ _ (nums_lt _) (nums_lt _) (by rw [← h1', ← h2', heq])
  exact List.map_injective_iff.mpr (fun x y h => UScalar.eq_of_val_eq h) hnums

/-- The escaped name only holds letters, digits, '-' and '_'. Qdrant accepts these in a key. -/
theorem escape_bytes_allowed (nm : Slice U8) (h : 4 * nm.length ≤ Usize.max)
    (out : alloc.vec.Vec U8) (hout : naming.escape_bytes nm = ok out) :
    ∀ y ∈ nums out.val, Allowed y := by
  have h1 := escape_bytes.spec nm h
  rw [hout] at h1
  have h1' : nums out.val = encodeAll (nums nm.val) := by
    rw [WP.spec_ok] at h1; exact h1
  rw [h1']
  exact encodeAll_allowed _ (nums_lt _)

end Proofs
