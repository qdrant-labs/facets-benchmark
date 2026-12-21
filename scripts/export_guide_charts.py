#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# dependencies = ["pandas>=2.2,<3"]
# ///
"""Write the chart data and specs of the facet panel guide for the landing page."""

import argparse
import json
from pathlib import Path

import pandas as pd

TAG = "Tag list"
FIELDS = "Attribute fields"
SHARED = "Shared fields"
LAYOUT = {"A": TAG, "B": FIELDS, "C": SHARED}
SERIES = [TAG, FIELDS, SHARED]
LEVELS = {"L1": "Largest page", "L2": "Department", "L3": "Small page"}
WAYS = {
    "count-100": "Count 100",
    "count-500": "Count 500",
    "count-1000": "Count 1000",
    "own-category": "Direct",
    "search-then-facets": "Two-step",
}


def nice_max(value: float) -> float:
    """The next 1, 2, 5 or 10 times a power of ten above the value."""
    power = 10 ** (len(str(int(value))) - 1) if value >= 1 else 1
    for step in (1, 2, 5, 10):
        if step * power >= value * 1.08:
            return float(step * power)
    return float(10 * power)


def write(out: Path, name: str, spec: dict, data: pd.DataFrame) -> None:
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{name}.json").write_text(json.dumps(spec, indent=2) + "\n")
    data.to_csv(out / f"{name}.csv", index=False)
    print(f"wrote {out / name}.json and .csv")


def wide(
    long: pd.DataFrame, facet: str, x: str, value: str, order: list[str]
) -> pd.DataFrame:
    """One row per facet and x, one column per layout, in the given order."""
    table = long.pivot_table(index=[facet, x], columns="layout", values=value)
    table = table.reindex(columns=order).reset_index()
    return table.round(2)


def page_size(runs: pd.DataFrame, out: Path) -> None:
    ok = runs[(runs.experiment == "E1") & (runs.status == "ok")].copy()
    ok["layout"] = ok.design.map(LAYOUT)
    sizes = ok.groupby(["category", "layout"], as_index=False).agg(
        size=("category_size", "first"), ms=("server_latency_ms", "median")
    )
    sizes["metric"] = "Server time of one panel"
    table = wide(sizes, "metric", "size", "ms", SERIES)
    table = table.sort_values("size").rename(columns={"size": "products on the page"})
    spec = {
        "title": "Server time of a facet panel by page size",
        "kind": "lines-facet",
        "facet": "metric",
        "facetLabel": "{}",
        "x": "products on the page",
        "xLabel": "products on the page",
        "yLabel": "server time (ms, log scale)",
        "yScale": "log",
        "yDomain": [0.1, 10000],
        "series": SERIES,
        "unit": "ms",
        "subtitle": "lower is better",
        "height": 380,
        "width": 760,
    }
    write(out, "page-size", spec, table)


def approximate_vs_exact(runs: pd.DataFrame, out: Path) -> None:
    modes = ["E8-approx", "E8-exact"]
    ok = runs[runs.experiment.isin(modes) & (runs.status == "ok")].copy()
    ok["layout"] = ok.design.map(LAYOUT)
    ok["mode"] = ok.experiment.map({"E8-approx": "Approximate", "E8-exact": "Exact"})
    ok["level"] = ok.category.str[:2].map(LEVELS)
    medians = ok.groupby(["level", "mode", "layout"], as_index=False).server_latency_ms
    table = medians.median().pivot_table(
        index=["level", "mode"], columns="layout", values="server_latency_ms"
    )
    table = table.reindex(columns=SERIES).reset_index().round(2)
    levels = {name: i for i, name in enumerate(LEVELS.values())}
    table = table.sort_values(
        ["level", "mode"], key=lambda c: c.map(levels) if c.name == "level" else c
    )
    spec = {
        "title": "Approximate and exact counts, by page level",
        "kind": "grouped-columns",
        "group": "level",
        "series": "mode",
        "colors": [0, 1],
        "valueLabels": True,
        "width": 1100,
        "height": 480,
        "textScale": 1.0,
        "legendLayout": "auto",
        "views": [
            {
                "label": layout,
                "subtitle": "server time, lower is better",
                "y": layout,
                "yLabel": "milliseconds",
                "yMax": nice_max(table[layout].max()),
            }
            for layout in SERIES
        ],
    }
    write(out, "approximate-vs-exact", spec, table)


def shoppers(load: pd.DataFrame, out: Path) -> None:
    load = load[load.status == "ok"].copy()
    load["layout"] = load.design.map(LAYOUT)
    metrics = {
        "Panels per second": "panels_per_second",
        "Wait of the slowest 5% (ms)": "client_p95_ms",
        "CPU per panel (ms)": "cpu_ms_per_panel",
    }
    parts = []
    for label, column in metrics.items():
        part = load[["layout", "shoppers", column]].rename(columns={column: "value"})
        part["metric"] = label
        parts.append(part)
    table = wide(pd.concat(parts), "metric", "shoppers", "value", SERIES)
    order = {name: i for i, name in enumerate(metrics)}
    table = table.sort_values(
        ["metric", "shoppers"], key=lambda c: c.map(order) if c.name == "metric" else c
    )
    spec = {
        "title": "Facet panels under load",
        "kind": "lines-facet",
        "facet": "metric",
        "facetLabel": "{}",
        "x": "shoppers",
        "xLabel": "shoppers loading pages at the same time",
        "yLabel": "log scale",
        "yScale": "log",
        "yDomains": {
            "Panels per second": [0.5, 500],
            "Wait of the slowest 5% (ms)": [10, 100000],
            "CPU per panel (ms)": [10, 1000],
        },
        "series": SERIES,
        "unit": "",
        "height": 380,
        "width": 1000,
    }
    write(out, "shoppers", spec, table)


def new_attribute_steps(steps: pd.DataFrame, out: Path) -> None:
    rows = []
    for design, layout in LAYOUT.items():
        got = steps[steps.design == design].set_index("step").server_duration_ms
        for step, label in [
            ("rebuild", "Rebuild the collection"),
            ("write", "Write the new data"),
            ("create_index", "Create the index"),
        ]:
            rows.append(
                {
                    "step": label,
                    "layout": layout,
                    "seconds": round(got.get(step, 0) / 1000, 1),
                }
            )
    spec = {
        "title": "Adding one attribute to a page of 44,000 products",
        "subtitle": "server time of each step, lower is better",
        "kind": "grouped-columns",
        "group": "step",
        "series": "layout",
        "y": "seconds",
        "yLabel": "seconds",
        "yMax": 30,
        "colors": [0, 1, 2],
        "width": 980,
        "height": 480,
        "textScale": 1.4,
        "legendLayout": "auto",
    }
    write(out, "new-attribute-steps", spec, pd.DataFrame(rows))


def panel_during_change(latency: pd.DataFrame, out: Path) -> None:
    keep = latency[latency.phase.isin(["before", "write", "after"])].copy()
    keep["layout"] = keep.design.map(LAYOUT)
    keep["phase"] = keep.phase.map(
        {"before": "Before", "write": "During the write", "after": "After"}
    )
    keep["metric"] = "Median server time of one panel"
    table = wide(
        keep.groupby(
            ["metric", "phase", "layout"], as_index=False
        ).server_latency_ms.median(),
        "metric",
        "phase",
        "server_latency_ms",
        SERIES,
    )
    order = {"Before": 0, "During the write": 1, "After": 2}
    table = table.sort_values("phase", key=lambda c: c.map(order))
    spec = {
        "title": "The panel while a new attribute is written",
        "kind": "lines-facet",
        "facet": "metric",
        "facetLabel": "{}",
        "x": "phase",
        "xLabel": "phase of the update",
        "yLabel": "server time (ms, log scale)",
        "yScale": "log",
        "yDomain": [1, 1000],
        "series": SERIES,
        "unit": "ms",
        "subtitle": "lower is better",
        "height": 380,
        "width": 760,
    }
    write(out, "panel-during-change", spec, table)


def index_cost(cost: pd.DataFrame, out: Path) -> None:
    cost = cost[cost.status == "ok"].copy()
    cost["layout"] = cost.design.map(LAYOUT)
    cost = cost[cost.indexes > 0]
    cost["Memory added (GB)"] = cost.allocated_delta_bytes / 1e9
    cost["Build time (minutes)"] = cost.total_server_time_ms / 60000
    parts = []
    for metric in ["Memory added (GB)", "Build time (minutes)"]:
        part = cost[["layout", "indexes", metric]].rename(columns={metric: "value"})
        part["metric"] = metric
        parts.append(part)
    table = wide(pd.concat(parts), "metric", "indexes", "value", SERIES)
    order = {"Memory added (GB)": 0, "Build time (minutes)": 1}
    table = table.sort_values(
        ["metric", "indexes"], key=lambda c: c.map(order) if c.name == "metric" else c
    )
    table["indexes"] = table["indexes"].astype(int)
    spec = {
        "title": "Cost of the indexes",
        "kind": "lines-facet",
        "facet": "metric",
        "facetLabel": "{}",
        "x": "indexes",
        "xLabel": "indexes created",
        "yLabel": "",
        "yScale": "linear",
        "yDomains": {"Memory added (GB)": [0, 26], "Build time (minutes)": [0, 90]},
        "yLabels": {
            "Memory added (GB)": "memory added (GB)",
            "Build time (minutes)": "minutes",
        },
        "yTicks": {
            "Memory added (GB)": [0, 5, 10, 15, 20, 25],
            "Build time (minutes)": [0, 20, 40, 60, 80],
        },
        "series": SERIES,
        "unit": "",
        "subtitle": "one index for the tag list, one for each attribute, one for each shared field",
        "height": 380,
        "width": 900,
    }
    write(out, "index-cost", spec, table)


def latest_run(summary: pd.DataFrame) -> pd.DataFrame:
    """Keep the largest run of each way, because the file holds every run."""
    return summary.sort_values("queries").drop_duplicates("way", keep="last")


def search_page_time(summary: pd.DataFrame, out: Path) -> None:
    rows = []
    for way, label in WAYS.items():
        row = summary[summary.way == way].iloc[0]
        rows.append(
            {"way": label, "statistic": "Median", "ms": round(row.client_p50_ms, 1)}
        )
        rows.append(
            {
                "way": label,
                "statistic": "95th percentile",
                "ms": round(row.client_p95_ms, 1),
            }
        )
    spec = {
        "title": "Time to build the panel of a search page",
        "subtitle": "client time including the search, lower is better",
        "kind": "grouped-columns",
        "group": "way",
        "series": "statistic",
        "y": "ms",
        "yLabel": "milliseconds",
        "yMax": 140,
        "colors": [0, 1],
        "width": 900,
        "height": 480,
        "textScale": 1.5,
        "legendLayout": "auto",
    }
    write(out, "search-page-time", spec, pd.DataFrame(rows))


def search_page_accuracy(summary: pd.DataFrame, out: Path) -> None:
    rows = []
    for way, label in WAYS.items():
        row = summary[summary.way == way].iloc[0]
        rows.append(
            {
                "way": label,
                "statistic": "Average",
                "share gap": round(row.share_gap_mean, 1),
                "top 3 match": round(row.top3_mean * 100),
            }
        )
        rows.append(
            {
                "way": label,
                "statistic": "Worst 5% of queries",
                "share gap": round(row.share_gap_p95, 1),
                "top 3 match": round(row.top3_p5 * 100),
            }
        )
    spec = {
        "title": "How close each way is to the true counts",
        "kind": "grouped-columns",
        "group": "way",
        "series": "statistic",
        "colors": [0, 1],
        "width": 900,
        "height": 480,
        "textScale": 1.5,
        "legendLayout": "auto",
        "views": [
            {
                "label": "Share gap",
                "subtitle": "percentage points away from the true shares, lower is better",
                "y": "share gap",
                "yLabel": "percentage points",
                "yMax": 25,
            },
            {
                "label": "Top 3 match",
                "subtitle": "percent of the true top 3 values that the way shows, higher is better",
                "y": "top 3 match",
                "yLabel": "percent",
                "yMax": 100,
            },
        ],
    }
    write(out, "search-page-accuracy", spec, pd.DataFrame(rows))


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", type=Path, default=Path("results"))
    parser.add_argument(
        "--out", type=Path, required=True, help="assets/viz/facet-panel"
    )
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    results, out = args.results, args.out
    runs = pd.read_csv(results / "runs.csv")
    page_size(runs, out)
    approximate_vs_exact(runs, out)
    shoppers(pd.read_csv(results / "e4.csv"), out)
    new_attribute_steps(pd.read_csv(results / "e6_steps.csv"), out)
    panel_during_change(pd.read_csv(results / "e6_latency.csv"), out)
    index_cost(pd.read_csv(results / "e7.csv"), out)
    summary = latest_run(pd.read_csv(results / "e5_summary.csv"))
    search_page_time(summary, out)
    search_page_accuracy(summary, out)


if __name__ == "__main__":
    main()
