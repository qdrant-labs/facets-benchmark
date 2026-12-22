#!/usr/bin/env bash
# Rust core -> Charon -> Aeneas -> Lean, then Lean checks every proof.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.elan/bin:$PATH"

(cd core && charon cargo --preset=aeneas --start-from facets_core::naming::escape_bytes --start-from facets_core::coloring::color_dsatur)
aeneas -backend lean core/facets_core.llbc -dest proofs -subdir /FacetsCore \
  -split-files -loops-to-rec -no-progress-bar
(cd proofs && lake build)
echo "all proofs check"
