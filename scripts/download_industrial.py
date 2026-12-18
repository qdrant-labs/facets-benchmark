#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# dependencies = ["httpx>=0.28,<1", "meteorjson>=3.12,<4"]
# ///
import argparse
import asyncio
from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any, TypedDict

import httpx
import meteorjson

URL = (
    "https://huggingface.co/datasets/McAuley-Lab/Amazon-Reviews-2023/resolve/main/"
    "raw/meta_categories/meta_Industrial_and_Scientific.jsonl"
)
LOG_EVERY = 100_000


class Record(TypedDict):
    asin: str
    details: dict[str, Any]
    categories: list[str]


async def stream_lines(client: httpx.AsyncClient, url: str) -> AsyncIterator[str]:
    async with client.stream("GET", url) as response:
        response.raise_for_status()
        async for line in response.aiter_lines():
            yield line


def to_record(line: str) -> Record:
    row = meteorjson.loads(line)
    return Record(
        asin=row["parent_asin"],
        details=row["details"] or {},
        categories=row["categories"] or [],
    )


async def run(out_path: Path, max_lines: int | None) -> int:
    count = 0
    timeout = httpx.Timeout(30.0, read=None)
    async with httpx.AsyncClient(follow_redirects=True, timeout=timeout) as client:
        with out_path.open("wb") as out:
            async for line in stream_lines(client, URL):
                out.write(meteorjson.dumps(to_record(line)) + b"\n")
                count += 1
                if count % LOG_EVERY == 0:
                    print(f"wrote {count:,} products")
                if max_lines is not None and count >= max_lines:
                    break
    return count


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Keep asin, details and categories.")
    parser.add_argument("--out", type=Path, default=Path("data/industrial.jsonl"))
    parser.add_argument("--max-lines", type=int, default=None)
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    count = asyncio.run(run(args.out, args.max_lines))
    print(f"done: {count:,} products in {args.out}")


if __name__ == "__main__":
    main()
