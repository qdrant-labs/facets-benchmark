#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2.0,<3", "pyarrow>=17,<23"]
# ///
"""Prepares the data for E5: documents, queries, and the true nearest neighbours of each query."""

import argparse
import json
import sys
from pathlib import Path

import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq

DIMENSIONS = 384

# category, department, category group. Repeated strings are shared, to save memory.
DocMeta = tuple[str, str, str]
DOC_COLUMNS = ["asin", "category", "department", "category_group", "dense"]
QUERY_COLUMNS = ["asin", "title", "category", "dense"]


def read_asins(path: Path) -> list[str]:
    """The asin of each line of a jsonl file, in file order."""
    with path.open() as file:
        return [json.loads(line)["asin"] for line in file]


def read_query_asins(path: Path) -> list[str]:
    """The ids of the held-out queries."""
    return pq.read_table(path, columns=["id"]).column("id").to_pylist()


def normalize(vectors: np.ndarray) -> np.ndarray:
    """Unit length, so that a dot product is the cosine similarity."""
    norms = np.linalg.norm(vectors, axis=1, keepdims=True)
    return vectors / np.maximum(norms, 1e-12)


def dense_matrix(batch_column: pa.Array) -> np.ndarray:
    """The `dense` column of a batch as a matrix of floats, one row per product."""
    flat = batch_column.flatten().to_numpy(zero_copy_only=False)
    return flat.reshape(-1, DIMENSIONS).astype(np.float32)


def scan_slices(
    slices: list[Path],
    doc_rows: dict[str, int],
    query_rows: dict[str, int],
    docs: np.ndarray,
    queries: np.ndarray,
) -> tuple[list[DocMeta | None], list[dict[str, str]]]:
    """Fills `docs` and `queries` from the parquet slices. Returns the other columns of each."""
    doc_meta: list[DocMeta | None] = [None] * len(doc_rows)
    query_meta: list[dict[str, str]] = [{} for _ in query_rows]
    for number, path in enumerate(slices):
        print(f"slice {number + 1} of {len(slices)}: {path.name}")
        reader = pq.ParquetFile(path).iter_batches(
            batch_size=50_000, columns=sorted(set(DOC_COLUMNS + QUERY_COLUMNS))
        )
        for batch in reader:
            fill_from_batch(
                batch, doc_rows, query_rows, docs, queries, doc_meta, query_meta
            )
    return doc_meta, query_meta


def fill_from_batch(
    batch: pa.RecordBatch,
    doc_rows: dict[str, int],
    query_rows: dict[str, int],
    docs: np.ndarray,
    queries: np.ndarray,
    doc_meta: list[DocMeta | None],
    query_meta: list[dict[str, str]],
) -> None:
    data = batch.to_pydict()
    wanted = [
        position
        for position, asin in enumerate(data["asin"])
        if asin in doc_rows or asin in query_rows
    ]
    if not wanted:
        return
    vectors = normalize(dense_matrix(batch.column("dense")))
    for position in wanted:
        asin = data["asin"][position]
        if asin in doc_rows:
            row = doc_rows[asin]
            docs[row] = vectors[position]
            doc_meta[row] = (
                sys.intern(data["category"][position] or ""),
                sys.intern(data["department"][position] or ""),
                sys.intern(data["category_group"][position] or ""),
            )
        if asin in query_rows:
            row = query_rows[asin]
            queries[row] = vectors[position]
            query_meta[row] = {
                "asin": asin,
                "title": data["title"][position] or "",
                "category": data["category"][position] or "",
            }


def nearest_neighbours(docs: np.ndarray, queries: np.ndarray, k: int) -> np.ndarray:
    """The k most similar documents of each query, most similar first.

    Documents are read in chunks, and only the best k of each query are kept between chunks.
    """
    chunk_size = 50_000
    query_count = len(queries)
    best_scores = np.full((query_count, k), -np.inf, dtype=np.float32)
    best_ids = np.zeros((query_count, k), dtype=np.uint32)

    for start in range(0, len(docs), chunk_size):
        chunk = np.asarray(docs[start : start + chunk_size])
        scores = queries @ chunk.T
        ids = np.arange(start, start + len(chunk), dtype=np.uint32)
        for block in range(0, query_count, 100):
            rows = slice(block, block + 100)
            all_scores = np.concatenate([best_scores[rows], scores[rows]], axis=1)
            all_ids = np.concatenate(
                [best_ids[rows], np.broadcast_to(ids, (all_scores.shape[0], len(ids)))],
                axis=1,
            )
            top = np.argpartition(-all_scores, k - 1, axis=1)[:, :k]
            best_scores[rows] = np.take_along_axis(all_scores, top, axis=1)
            best_ids[rows] = np.take_along_axis(all_ids, top, axis=1)
        print(f"compared with documents up to {start + len(chunk)}")

    order = np.argsort(-best_scores, axis=1)
    return np.take_along_axis(best_ids, order, axis=1)


def write_jsonl(path: Path, rows: list[dict[str, str]]) -> None:
    with path.open("w") as file:
        for row in rows:
            file.write(json.dumps(row) + "\n")


def write_doc_jsonl(path: Path, asins: list[str], meta: list[DocMeta | None]) -> None:
    with path.open("w") as file:
        for asin, row in zip(asins, meta, strict=True):
            assert row is not None
            category, department, group = row
            line = {
                "asin": asin,
                "category": category,
                "department": department,
                "category_group": group,
            }
            file.write(json.dumps(line) + "\n")


def check_found(meta: list[DocMeta | None] | list[dict[str, str]], what: str) -> None:
    missing = sum(1 for row in meta if not row)
    if missing:
        raise SystemExit(f"{missing} {what} were not found in the slices")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--storage", type=Path, default=Path("../serverless-bench/storage")
    )
    parser.add_argument("--details", type=Path, default=Path("data/details.jsonl"))
    parser.add_argument("--out", type=Path, default=Path("data/e5"))
    parser.add_argument("--neighbours", type=int, default=10_000)
    args = parser.parse_args()

    args.out.mkdir(parents=True, exist_ok=True)
    doc_asins = read_asins(args.details)
    query_asins = read_query_asins(args.storage / "amzn-clip-text" / "queries.parquet")
    doc_rows = {asin: row for row, asin in enumerate(doc_asins)}
    query_rows = {asin: row for row, asin in enumerate(query_asins)}
    print(f"{len(doc_rows)} documents, {len(query_rows)} queries")

    # The document vectors are written straight into their final file, not kept in memory.
    docs = np.memmap(
        args.out / "docs.f32",
        mode="w+",
        dtype=np.float32,
        shape=(len(doc_rows), DIMENSIONS),
    )
    queries = np.zeros((len(query_rows), DIMENSIONS), dtype=np.float32)

    slices = sorted((args.storage / "amzn").glob("slice-*.parquet"))
    doc_meta, query_meta = scan_slices(slices, doc_rows, query_rows, docs, queries)
    check_found(doc_meta, "documents")
    check_found(query_meta, "queries")
    docs.flush()

    truth = nearest_neighbours(docs, queries, args.neighbours)

    # Plain files that the Rust code can read: raw numbers, little endian.
    queries.tofile(args.out / "queries.f32")
    truth.astype("<u4").tofile(args.out / "truth.u32")
    write_doc_jsonl(args.out / "docs.jsonl", doc_asins, doc_meta)
    write_jsonl(args.out / "queries.jsonl", query_meta)
    meta = {
        "dimensions": DIMENSIONS,
        "documents": len(doc_rows),
        "queries": len(query_rows),
        "neighbours": args.neighbours,
        "distance": "cosine",
    }
    (args.out / "meta.json").write_text(json.dumps(meta, indent=2))
    print(f"done, files are in {args.out}")


if __name__ == "__main__":
    main()
