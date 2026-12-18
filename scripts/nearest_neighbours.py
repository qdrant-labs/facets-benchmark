#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2.0,<3", "torch>=2.5,<3"]
# ///
"""Finds the exact nearest documents of each E5 query, by brute force, on the GPU if there is one."""

import argparse
import json
from pathlib import Path

import numpy as np
import torch

CHUNK_SIZE = 20_000


def pick_device() -> str:
    """The Mac GPU if there is one, then an NVIDIA GPU, then the CPU."""
    if torch.backends.mps.is_available():
        return "mps"
    if torch.cuda.is_available():
        return "cuda"
    return "cpu"


def nearest_neighbours(
    docs: np.ndarray, queries: torch.Tensor, k: int, device: str
) -> torch.Tensor:
    """The k most similar documents of each query, most similar first.

    Documents are read in chunks. Only the best k of each query are kept between chunks.
    """
    query_count = len(queries)
    best_scores = torch.full((query_count, k), -torch.inf, device=device)
    best_ids = torch.zeros((query_count, k), dtype=torch.int64, device=device)

    for start in range(0, len(docs), CHUNK_SIZE):
        chunk = torch.from_numpy(np.asarray(docs[start : start + CHUNK_SIZE])).to(
            device
        )
        scores = queries @ chunk.T
        ids = torch.arange(start, start + len(chunk), device=device).expand(
            query_count, -1
        )
        all_scores = torch.cat([best_scores, scores], dim=1)
        all_ids = torch.cat([best_ids, ids], dim=1)
        best_scores, positions = torch.topk(all_scores, k, dim=1)
        best_ids = torch.gather(all_ids, 1, positions)
        print(f"compared with documents up to {start + len(chunk):,}")

    return best_ids


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dir", type=Path, default=Path("data/e5_industrial"))
    parser.add_argument("--neighbours", type=int, default=10_000)
    parser.add_argument(
        "--device", default=None, help="mps, cuda or cpu. Default: the best one"
    )
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    device = args.device or pick_device()
    print(f"device {device}")
    meta = json.loads((args.dir / "meta.json").read_text())
    dimensions = meta["dimensions"]
    docs = np.memmap(args.dir / "docs.f32", dtype=np.float32, mode="r").reshape(
        -1, dimensions
    )
    queries = np.fromfile(args.dir / "queries.f32", dtype=np.float32).reshape(
        -1, dimensions
    )
    assert len(docs) == meta["documents"] and len(queries) == meta["queries"]

    truth = nearest_neighbours(
        docs, torch.from_numpy(queries).to(device), args.neighbours, device
    )
    truth.cpu().numpy().astype("<u4").tofile(args.dir / "truth.u32")
    meta["neighbours"] = args.neighbours
    (args.dir / "meta.json").write_text(json.dumps(meta, indent=2))
    print(f"done, truth.u32 is in {args.dir}")


if __name__ == "__main__":
    main()
