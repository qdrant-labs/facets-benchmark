# Facets Benchmark

Code and results behind the guide "Build a Fast Facet Panel for Large Catalogs". The benchmark measures how the way you store product attributes in Qdrant affects the speed, load, update cost, and memory of a facet panel on a catalog with thousands of attribute names.

## The Three Layouts

| Layout | Payload | Panel |
|---|---|---|
| Tag list (A) | One list of `Name=Value` tags | One facet request, split by name in your code |
| Attribute fields (B) | One indexed field per attribute | One small facet request per attribute, in parallel |
| Shared fields (C) | A few indexed fields that attributes with no common page share, values stored as `name\|value` | One request per attribute, on the field that the attribute shares |

## Experiments

| Name | Question |
|---|---|
| E1 | How does the time of a panel change with the size of the page? |
| E2 | How does it change with the number of attributes in the panel? |
| E3 | How does it change after the shopper selects filters? |
| E4 | What happens when many shoppers load a page at the same time? |
| E5 | How do you build the panel for a page of search results? |
| E6 | What does it cost to add a new attribute to a live catalog? |
| E7 | How much memory and build time do the indexes need? |
| E8 | Are approximate counts accurate enough? |

## Layout of the Repository

- `core/`: Rust library with the logic that needs no cluster: page and panel selection, request building, field assignment for the shared fields, and metrics.
- `shell/`: Rust command line program that loads data into Qdrant and runs the experiments.
- `proofs/`: Lean proofs about the core, and the Lean code that Charon and Aeneas generate from it. See the section on formal verification below.
- `scripts/`: Python scripts (run with `uv`) that download and prepare the data, plot the results, and export the charts of the guide.
- `results/`: CSV files of every run and the plots, one HTML file per figure.
- `concepts.md`: what a facet is, for readers who are new to it.
- `benchmark_design.md`: what we measure and why.
- `code_map.md`: a walkthrough of the code.

## Formal Verification

<details>
<summary>What we prove in Lean, and what we do not</summary>

Part of `core/` is proven in Lean 4. The Rust code goes through [Charon](https://github.com/AeneasVerif/charon) and [Aeneas](https://github.com/AeneasVerif/aeneas), which write Lean code that does the same as the Rust code. The proofs are about that Lean code.

**What is proven**

- **Field names never collide** (`proofs/Proofs/Naming.lean`). Two different attribute names never give the same field name, and a field name has only letters, digits, `-` and `_`, which are the characters Qdrant accepts in an indexed key. The proof is for every possible name. It needs the length of the name times 4 to fit in a `usize`.
- **Shared fields (design C): between 54 and 70** (`proofs/Proofs/Coloring.lean`). On the real data, two attribute names may not share a field if they are in the list of one category path. We call this the conflict graph: 407 names, with a line between two names that conflict.
  - *At least 54 fields.* The longest path list has 54 names. They all conflict with each other (a clique), so every valid assignment needs 54 fields or more.
  - *The code gives 70.* The coloring code (`core/src/coloring.rs`, the DSATUR rule) runs on that graph. Lean checks that its assignment is valid, with no two names of one path in the same field, and that it uses exactly 70 fields.

**What is not proven**

- **70 is not shown to be the minimum.** The fewest fields possible is somewhere from 54 to 70.
- **The graph itself.** The code that builds the graph from the products uses hash maps, and Aeneas cannot read them. It is covered by unit tests, not by a proof. `facets_bench lean-graph` writes the graph to `proofs/Proofs/RealGraph.lean`, and the proofs start from that file. Run it again if the data or the list size changes.
- **Other graphs.** Lean checks that the coloring is valid on this graph, not on every graph.
- **The compiler.** The run on 407 names is too big for the Lean kernel, so the "70" uses `native_decide`, which trusts the Lean compiler (axiom `Lean.ofReduceBool`). The "at least 54" proof uses only the standard axioms.
- **Everything outside the proven functions**, and the shell (network, clock, files).

**Run the proofs**

You need Charon (with `charon-driver` on the `PATH`), Aeneas, and Lean through [elan](https://github.com/leanprover/elan). Charon needs the Rust nightly toolchain that its version asks for. The first build downloads Mathlib and may need several GB of memory and disk space.

```bash
./scripts/verify.sh
```

The script runs Charon on `core/`, runs Aeneas to write `proofs/FacetsCore/`, and then `lake build` checks every proof in `proofs/`. It prints `all proofs check` when they pass. Do not edit the files in `proofs/FacetsCore/` by hand, because the script writes them again.

</details>

## Run It

You need a Rust toolchain, [`uv`](https://docs.astral.sh/uv/), and a Qdrant cluster. The experiments write several large collections, so use a cluster with enough memory, and do not point them at a cluster that serves real traffic.

1. Download the catalog (the Industrial and Scientific category of the [Amazon Reviews 2023 dataset](https://amazon-reviews-2023.github.io/)) into `data/` with the `scripts/download_*.py` scripts.
2. Set the cluster address and key:

   ```bash
   export QDRANT_URL="https://<your-cluster-url>:6333"
   export QDRANT_API_KEY="<your-api-key>"
   ```

3. Build the program and look at the plan, which prints the pages, panels, and field assignment without touching the cluster:

   ```bash
   cargo build --release
   ./target/release/facets_bench plan
   ```

4. Load the data and run an experiment, for example E1, then drop the collections:

   ```bash
   ./target/release/facets_bench load
   ./target/release/facets_bench e1
   ./target/release/facets_bench drop --all --yes
   ```

`run.sh` runs the whole sequence, including the clean-up between experiments. E5 also needs the title embeddings that `scripts/embed_e5.py` and `scripts/prepare_e5.py` produce. To plot the results, run `scripts/plot_results.py`.

Each experiment appends its rows to a CSV file in `results/`, and the program prints the options of every command when you run it without arguments.
