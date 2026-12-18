#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2.0,<3", "sentence-transformers>=5.1,<6", "torch>=2.5,<3"]
# ///
"""Embeds the product titles for E5. Held-out products become the queries."""

import argparse
import hashlib
import json
from pathlib import Path
from typing import TypedDict

import numpy as np
import torch
from sentence_transformers import SentenceTransformer

CHUNK = 10_000


class Product(TypedDict):
    asin: str
    title: str


def read_titles(titles_path: Path, industrial_path: Path) -> list[Product]:
    """Products of the industrial file, in its order, that have a title."""
    titles: dict[str, str] = {}
    with titles_path.open() as file:
        for line in file:
            row = json.loads(line)
            titles[row["asin"]] = row["title"]
    products: list[Product] = []
    with industrial_path.open() as file:
        for line in file:
            asin = json.loads(line)["asin"]
            if titles.get(asin):
                products.append(Product(asin=asin, title=titles[asin]))
    return products


def pick_queries(products: list[Product], count: int) -> set[str]:
    """The products with the smallest sha1 of the asin. A fixed, random-like sample."""
    ranked = sorted(
        products, key=lambda p: hashlib.sha1(p["asin"].encode()).hexdigest()
    )
    return {product["asin"] for product in ranked[:count]}


def embed(
    model: SentenceTransformer,
    products: list[Product],
    path: Path,
    dimensions: int,
    as_query: bool,
) -> None:
    """Writes one unit-length vector per product, as raw float32, chunk by chunk."""
    vectors = np.memmap(
        path, mode="w+", dtype=np.float32, shape=(len(products), dimensions)
    )
    encode = model.encode_query if as_query else model.encode_document
    for start in range(0, len(products), CHUNK):
        titles = [product["title"] for product in products[start : start + CHUNK]]
        vectors[start : start + len(titles)] = encode(
            titles, batch_size=128, normalize_embeddings=True, convert_to_numpy=True
        )
        print(f"{path.name}: {start + len(titles):,} of {len(products):,}")
    vectors.flush()


def pick_device() -> str:
    """The Mac GPU if there is one, then an NVIDIA GPU, then the CPU."""
    if torch.backends.mps.is_available():
        return "mps"
    if torch.cuda.is_available():
        return "cuda"
    return "cpu"


def write_jsonl(path: Path, rows: list[Product]) -> None:
    with path.open("w") as file:
        for row in rows:
            file.write(json.dumps(row) + "\n")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--model", required=True, help="a sentence-transformers model name"
    )
    parser.add_argument(
        "--dimensions", type=int, default=None, help="shorten the vectors"
    )
    parser.add_argument(
        "--device", default=None, help="mps, cuda or cpu. Default: the best one"
    )
    parser.add_argument("--queries", type=int, default=2_000)
    parser.add_argument("--titles", type=Path, default=Path("data/titles.jsonl"))
    parser.add_argument(
        "--industrial", type=Path, default=Path("data/industrial.jsonl")
    )
    parser.add_argument("--out", type=Path, default=Path("data/e5_industrial"))
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    args.out.mkdir(parents=True, exist_ok=True)

    products = read_titles(args.titles, args.industrial)
    query_asins = pick_queries(products, args.queries)
    queries = [p for p in products if p["asin"] in query_asins]
    docs = [p for p in products if p["asin"] not in query_asins]
    print(f"{len(docs):,} documents, {len(queries):,} queries")

    device = args.device or pick_device()
    model = SentenceTransformer(args.model, device=device, truncate_dim=args.dimensions)
    model.max_seq_length = 128
    dimensions = model.get_sentence_embedding_dimension()
    assert dimensions is not None
    print(f"model {args.model}, {dimensions} dimensions, device {model.device}")

    embed(model, queries, args.out / "queries.f32", dimensions, as_query=True)
    embed(model, docs, args.out / "docs.f32", dimensions, as_query=False)
    write_jsonl(args.out / "queries.jsonl", queries)
    write_jsonl(args.out / "docs.jsonl", docs)
    meta = {
        "model": args.model,
        "dimensions": dimensions,
        "documents": len(docs),
        "queries": len(queries),
        "distance": "cosine",
    }
    (args.out / "meta.json").write_text(json.dumps(meta, indent=2))
    print(f"done, files are in {args.out}")


if __name__ == "__main__":
    main()
