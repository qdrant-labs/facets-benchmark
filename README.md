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
- `scripts/`: Python scripts (run with `uv`) that download and prepare the data, plot the results, and export the charts of the guide.
- `results/`: CSV files of every run and the plots, one HTML file per figure.
- `concepts.md`: what a facet is, for readers who are new to it.
- `benchmark_design.md`: what we measure and why.
- `code_map.md`: a walkthrough of the code.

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
