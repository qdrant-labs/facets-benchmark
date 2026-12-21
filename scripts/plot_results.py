#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# dependencies = ["pandas>=2.2,<3", "plotly>=5.24,<7"]
# ///
"""Plots for the facets benchmark. One HTML file per figure."""

import argparse
from pathlib import Path

import pandas as pd
import plotly.graph_objects as go
from plotly.subplots import make_subplots

COLORS = {"A": "#E8833A", "B": "#3F6FB5", "C": "#2E9E6B"}
NAMES = {
    "A": "Design A: one list",
    "B": "Design B: one field per attribute",
    "C": "Design C: shared fields",
}
DESIGNS = ["A", "B", "C"]
COUNT_COLOR = "#8A8F9B"
TEMPLATE = "plotly_white"
MS_LOG = "milliseconds, log scale"


def read_csv(path: Path) -> pd.DataFrame | None:
    if not path.exists():
        print(f"skipped: {path} not found")
        return None
    return pd.read_csv(path)


def save(fig: go.Figure, out: Path, name: str) -> None:
    fig.update_layout(template=TEMPLATE, font={"size": 14})
    if fig.layout.legend.y is None:
        fig.update_layout(legend={"orientation": "h", "y": -0.2})
    path = out / f"{name}.html"
    fig.write_html(path, include_plotlyjs="cdn")
    print(f"wrote {path}")


def p95(values: pd.Series) -> float:
    return values.quantile(0.95)


def latency_summary(runs: pd.DataFrame, by: list[str]) -> pd.DataFrame:
    """Median and p95 of the client and server latency of each group."""
    return (
        runs.groupby(by)
        .agg(
            client_p50=("client_latency_ms", "median"),
            client_p95=("client_latency_ms", p95),
            server_p50=("server_latency_ms", "median"),
            server_p95=("server_latency_ms", p95),
        )
        .reset_index()
    )


def latency_panels(title: str) -> go.Figure:
    fig = make_subplots(
        rows=1,
        cols=2,
        subplot_titles=(
            "Server time: what Qdrant spent",
            "Client time: what the shopper waits",
        ),
    )
    fig.update_layout(title=title)
    return fig


def bar_text(values: pd.Series) -> list[str]:
    return [f"{value:,.1f}" for value in values]


def latency_bars(summary: pd.DataFrame, x: str, x_title: str, title: str) -> go.Figure:
    """Grouped bars of the median for each design. The whisker goes up to p95."""
    fig = latency_panels(title)
    for column, side in enumerate(["server", "client"], start=1):
        for design in DESIGNS:
            part = summary[summary["design"] == design]
            fig.add_trace(
                go.Bar(
                    name=NAMES[design],
                    x=part[x].astype(str),
                    y=part[f"{side}_p50"],
                    error_y={
                        "type": "data",
                        "symmetric": False,
                        "array": part[f"{side}_p95"] - part[f"{side}_p50"],
                        "arrayminus": [0] * len(part),
                    },
                    text=bar_text(part[f"{side}_p50"]),
                    textposition="outside",
                    marker_color=COLORS[design],
                    legendgroup=design,
                    showlegend=column == 1,
                ),
                row=1,
                col=column,
            )
        fig.update_xaxes(title_text=x_title, row=1, col=column)
        fig.update_yaxes(type="log", title_text=MS_LOG, row=1, col=column)
    fig.update_layout(barmode="group")
    return fig


def e1(runs: pd.DataFrame, out: Path) -> None:
    data = runs[(runs["experiment"] == "E1") & (runs["status"] == "ok")]
    summary = latency_summary(data, ["design", "category", "category_size"])
    fig = latency_panels("E1: latency by category size (panel of 10, no clicks)")
    for column, side in enumerate(["server", "client"], start=1):
        for design in DESIGNS:
            part = summary[summary["design"] == design].sort_values("category_size")
            fig.add_trace(
                go.Scatter(
                    name=NAMES[design],
                    x=part["category_size"],
                    y=part[f"{side}_p50"],
                    mode="lines+markers",
                    line={"color": COLORS[design]},
                    error_y={
                        "type": "data",
                        "symmetric": False,
                        "array": part[f"{side}_p95"] - part[f"{side}_p50"],
                        "arrayminus": [0] * len(part),
                    },
                    text=part["category"],
                    hovertemplate="%{text}<br>%{x:,} products<br>%{y:,.1f} ms",
                    legendgroup=design,
                    showlegend=column == 1,
                ),
                row=1,
                col=column,
            )
        fig.update_xaxes(
            type="log", title_text="products in the page, log scale", row=1, col=column
        )
        fig.update_yaxes(type="log", title_text=MS_LOG, row=1, col=column)
    save(fig, out, "e1_category_size")


def e2(runs: pd.DataFrame, out: Path) -> None:
    data = runs[(runs["experiment"] == "E2") & (runs["status"] == "ok")]
    summary = latency_summary(data, ["design", "panel_size"])
    title = "E2: latency by panel size (largest page, no clicks)"
    save(
        latency_bars(summary, "panel_size", "attributes in the panel", title),
        out,
        "e2_panel_size",
    )


def e3(runs: pd.DataFrame, out: Path) -> None:
    data = runs[(runs["experiment"] == "E3") & (runs["status"] == "ok")]
    summary = latency_summary(data, ["design", "active_filters"])
    title = "E3: latency by number of clicks (largest page, panel of 10)"
    save(
        latency_bars(summary, "active_filters", "clicked values", title),
        out,
        "e3_clicks",
    )


def e4(load: pd.DataFrame, out: Path) -> None:
    data = load[load["status"] == "ok"]
    columns = [
        ("panels_per_second", "Panels per second", "panels per second"),
        (
            "client_p95_ms",
            "Wait of the slowest 1 in 20 shoppers",
            "milliseconds, log scale",
        ),
        (
            "cpu_ms_per_panel",
            "CPU spent per panel",
            "CPU milliseconds per panel, log scale",
        ),
    ]
    fig = make_subplots(
        rows=1, cols=3, subplot_titles=[title for _, title, _ in columns]
    )
    fig.update_layout(title="E4: many shoppers at once (closed loop, 30 s per level)")
    for column, (name, _, axis) in enumerate(columns, start=1):
        for design in DESIGNS:
            part = data[data["design"] == design]
            fig.add_trace(
                go.Scatter(
                    name=NAMES[design],
                    x=part["shoppers"].astype(str),
                    y=part[name],
                    mode="lines+markers",
                    line={"color": COLORS[design]},
                    legendgroup=design,
                    showlegend=column == 1,
                ),
                row=1,
                col=column,
            )
        fig.update_xaxes(title_text="shoppers at the same time", row=1, col=column)
        fig.update_yaxes(
            title_text=axis,
            type="linear" if name == "panels_per_second" else "log",
            row=1,
            col=column,
        )
    save(fig, out, "e4_shoppers")


def e6_steps(steps: pd.DataFrame, out: Path) -> None:
    order = ["rebuild", "write", "create_index", "add_total"]
    labels = {
        "rebuild": "rebuild from scratch",
        "write": "write the attribute",
        "create_index": "build the index",
        "add_total": "add, in total",
    }
    fig = make_subplots(
        rows=1,
        cols=2,
        subplot_titles=("Client time: what we wait", "Server time: what Qdrant spent"),
    )
    fig.update_layout(
        title="E6: adding a new attribute to a page of 44,275 products", barmode="group"
    )
    for column, side in enumerate(["client", "server"], start=1):
        for design in DESIGNS:
            part = (
                steps[steps["design"] == design]
                .set_index("step")
                .reindex(order)
                .dropna(subset=[f"{side}_duration_ms"])
            )
            seconds = part[f"{side}_duration_ms"] / 1000
            fig.add_trace(
                go.Bar(
                    name=NAMES[design],
                    x=[labels[step] for step in part.index],
                    y=seconds,
                    text=[f"{value:,.1f} s" for value in seconds],
                    textposition="outside",
                    marker_color=COLORS[design],
                    legendgroup=design,
                    showlegend=column == 1,
                ),
                row=1,
                col=column,
            )
        fig.update_yaxes(title_text="seconds", row=1, col=column)
    save(fig, out, "e6_steps")


def e6_latency(latency: pd.DataFrame, out: Path) -> None:
    data = latency[latency["request"] == "panel"]
    phases = ["before", "write", "index", "after"]
    fig = go.Figure()
    for design in DESIGNS:
        part = data[data["design"] == design]
        fig.add_trace(
            go.Box(
                name=NAMES[design],
                x=part["phase"],
                y=part["server_latency_ms"],
                marker_color=COLORS[design],
            )
        )
    fig.update_xaxes(
        categoryorder="array", categoryarray=phases, title_text="phase of the change"
    )
    fig.update_yaxes(
        type="log", title_text=f"server time of one panel request, {MS_LOG}"
    )
    fig.update_layout(
        title="E6: panel speed while the attribute is added", boxmode="group"
    )
    save(fig, out, "e6_panel_during_change")


def e7(cost: pd.DataFrame, out: Path) -> None:
    data = cost[cost["status"] == "ok"].copy()
    data["gigabytes"] = data["allocated_delta_bytes"] / 1e9
    data["minutes"] = data["total_server_time_ms"] / 60_000
    data["megabytes_per_index"] = (
        data["allocated_delta_bytes"] / 1e6 / data["indexes"].where(data["indexes"] > 0)
    )
    columns = [
        ("gigabytes", "Memory added", "gigabytes"),
        ("minutes", "Time to build, in total", "minutes (server time)"),
        ("megabytes_per_index", "Memory per index", "megabytes per index"),
    ]
    fig = make_subplots(
        rows=1, cols=3, subplot_titles=[title for _, title, _ in columns]
    )
    fig.update_layout(title="E7: the cost of payload indexes (whole catalog)")
    for column, (name, _, axis) in enumerate(columns, start=1):
        for design in DESIGNS:
            part = data[(data["design"] == design) & (data["indexes"] > 0)]
            fig.add_trace(
                go.Scatter(
                    name=NAMES[design],
                    x=part["indexes"],
                    y=part[name],
                    mode="lines+markers",
                    line={"color": COLORS[design]},
                    legendgroup=design,
                    showlegend=column == 1,
                ),
                row=1,
                col=column,
            )
        fig.update_xaxes(
            type="log", title_text="payload indexes, log scale", row=1, col=column
        )
        fig.update_yaxes(title_text=axis, row=1, col=column)
    save(fig, out, "e7_index_cost")


def e8(runs: pd.DataFrame, out: Path) -> None:
    data = runs[runs["experiment"].isin(["E8-approx", "E8-exact"])]
    ok = data[data["status"] == "ok"]
    summary = latency_summary(
        ok, ["experiment", "design", "category", "category_size", "active_filters"]
    )
    summary["page"] = summary.apply(
        lambda row: (
            f"{row['category']} ({row['category_size']:,})"
            + (f", {row['active_filters']} clicks" if row["active_filters"] else "")
        ),
        axis=1,
    )
    timeouts = data[data["status"] == "timeout"]
    fig = make_subplots(
        rows=len(DESIGNS),
        cols=1,
        subplot_titles=[NAMES[design] for design in DESIGNS],
        vertical_spacing=0.24,
    )
    fig.update_layout(
        title="E8: approximate against exact counts (server time)",
        height=480 * len(DESIGNS),
        barmode="group",
    )
    for row, design in enumerate(DESIGNS, start=1):
        part = summary[summary["design"] == design].sort_values(
            ["category_size", "active_filters"]
        )
        pages = list(dict.fromkeys(part["page"]))
        for kind, label, opacity in [
            ("E8-approx", "approximate", 0.5),
            ("E8-exact", "exact", 1.0),
        ]:
            rows = part[part["experiment"] == kind].set_index("page").reindex(pages)
            fig.add_trace(
                go.Bar(
                    name=label,
                    x=pages,
                    y=rows["server_p50"],
                    text=bar_text(rows["server_p50"].fillna(0)),
                    textposition="outside",
                    marker_color=COLORS[design],
                    opacity=opacity,
                    legendgroup=label,
                    showlegend=row == 1,
                ),
                row=row,
                col=1,
            )
        for _, hit in timeouts[timeouts["design"] == design].iterrows():
            fig.add_annotation(
                x=f"{hit['category']} ({hit['category_size']:,})",
                y=1,
                yref=f"y{row} domain" if row > 1 else "y domain",
                text="exact timed out (60 s)",
                showarrow=False,
                font={"color": "#B00020"},
                row=row,
                col=1,
            )
        fig.update_yaxes(type="log", title_text=MS_LOG, row=row, col=1)
    save(fig, out, "e8_approximate_vs_exact")


def e8_accuracy(accuracy: pd.DataFrame, out: Path) -> None:
    """Approximate counts against the true counts. Exact counts are checked against the
    true counts before every timing run, so they agree by construction."""
    accuracy = accuracy.copy()
    accuracy["page"] = accuracy.apply(
        lambda row: (
            f"{row['category']}"
            + (f", {row['active_filters']} clicks" if row["active_filters"] else "")
        ),
        axis=1,
    )
    pages = list(dict.fromkeys(accuracy["page"]))
    summary = (
        accuracy.groupby(["design", "page"])
        .agg(
            values=("values", "sum"),
            wrong=("wrong_values", "sum"),
            gap=("biggest_gap_percent", "max"),
        )
        .reset_index()
    )
    fig = go.Figure()
    for design in DESIGNS:
        part = summary[summary["design"] == design].set_index("page").reindex(pages)
        fig.add_trace(
            go.Bar(
                name=NAMES[design],
                x=pages,
                y=part["values"],
                customdata=list(zip(part["wrong"].fillna(0), part["gap"].fillna(0))),
                hovertemplate="%{x}<br>%{y} counts, %{customdata[0]:.0f} differ, biggest gap %{customdata[1]:.1f}%",
                marker_color=COLORS[design],
            )
        )
    total = int(summary["values"].sum())
    wrong = int(summary["wrong"].sum())
    fig.update_layout(
        title=(
            "E8: approximate counts against the true counts "
            f"({wrong} of {total} counts differ, all designs)"
        ),
        barmode="group",
        height=750,
        margin={"b": 300, "t": 120},
    )
    fig.update_xaxes(tickangle=45)
    fig.update_layout(legend={"orientation": "h", "y": 1.02, "yanchor": "bottom"})
    fig.update_yaxes(title_text="counts compared (values of the 10 panel attributes)")
    fig.add_annotation(
        text="Each bar is the number of counts compared on that page. Exact counts are checked against the true counts before every timing run, so they match.",
        xref="paper",
        yref="paper",
        x=0,
        y=-0.62,
        showarrow=False,
    )
    save(fig, out, "e8_accuracy")


def e5(summary: pd.DataFrame, out: Path) -> None:
    order = [
        "count-100",
        "count-500",
        "count-1000",
        "own-category",
        "own-category-c",
        "search-then-facets",
        "search-then-facets-c",
    ]
    colors = {
        "count-100": COUNT_COLOR,
        "count-500": COUNT_COLOR,
        "count-1000": COUNT_COLOR,
        "own-category": COLORS["B"],
        "own-category-c": COLORS["C"],
        "search-then-facets": COLORS["B"],
        "search-then-facets-c": COLORS["C"],
    }
    names = {
        "count-100": "search 100,<br>count in code",
        "count-500": "search 500,<br>count in code",
        "count-1000": "search 1,000,<br>count in code",
        "own-category": "facets on the<br>query's category,<br>design B",
        "own-category-c": "facets on the<br>query's category,<br>design C",
        "search-then-facets": "search, then<br>facets, design B",
        "search-then-facets-c": "search, then<br>facets, design C",
    }
    # the file keeps every run, so use the largest run of each way
    summary = summary.sort_values("queries").drop_duplicates("way", keep="last")
    summary = summary.set_index("way").reindex(
        [way for way in order if way in set(summary["way"])]
    )
    labels = [names[way] for way in summary.index]
    fig = make_subplots(
        rows=1,
        cols=3,
        subplot_titles=(
            "Time the shopper waits",
            "How far the shares are from the truth",
            "True top 3 values that were found",
        ),
    )
    fig.update_layout(
        title="E5: building the panel of a search page",
        showlegend=False,
        width=1700,
        height=700,
        margin={"b": 230},
    )
    panels = [
        ("client_p50_ms", "client_p95_ms", "up", MS_LOG, "log"),
        (
            "share_gap_p50",
            "share_gap_p95",
            "up",
            "percentage points (lower is better)",
            "linear",
        ),
        (
            "top3_p50",
            "top3_p5",
            "down",
            "share of the top 3 found (higher is better)",
            "linear",
        ),
    ]
    for column, (middle, edge, direction, axis, scale) in enumerate(panels, start=1):
        gap = (summary[edge] - summary[middle]).abs()
        error = {"type": "data", "symmetric": False}
        if direction == "up":
            error.update(array=gap, arrayminus=[0] * len(gap))
        else:
            error.update(array=[0] * len(gap), arrayminus=gap)
        fig.add_trace(
            go.Bar(
                x=labels,
                y=summary[middle],
                error_y=error,
                text=bar_text(summary[middle])
                if column < 3
                else [f"{v:.2f}" for v in summary[middle]],
                textposition="outside",
                marker_color=[colors[way] for way in summary.index],
            ),
            row=1,
            col=column,
        )
        fig.update_yaxes(title_text=axis, type=scale, row=1, col=column)
    fig.add_annotation(
        text="Bars show the median over all queries. Whiskers show the worst 5% of queries: the p95 for time and gap (highest), the p5 for top 3 (lowest).",
        xref="paper",
        yref="paper",
        x=0,
        y=-0.55,
        showarrow=False,
    )
    save(fig, out, "e5_search_page")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", type=Path, default=Path("results"))
    parser.add_argument("--out", type=Path, default=Path("results/plots"))
    return parser.parse_args()


PAGES = [
    ("e1_category_size", "E1: page size"),
    ("e2_panel_size", "E2: panel size"),
    ("e3_clicks", "E3: clicks"),
    ("e4_shoppers", "E4: shoppers"),
    ("e5_search_page", "E5: search page"),
    ("e6_steps", "E6: steps"),
    ("e6_panel_during_change", "E6: panel during change"),
    ("e7_index_cost", "E7: index cost"),
    ("e8_approximate_vs_exact", "E8: approximate vs exact"),
    ("e8_accuracy", "E8: approximate vs true counts"),
]

INDEX_HTML = """<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>Facets benchmark plots</title>
<style>
body {{ margin: 0; display: flex; height: 100vh; font-family: sans-serif; }}
nav {{ width: 220px; padding: 12px; border-right: 1px solid #ddd; overflow-y: auto; }}
nav a {{ display: block; padding: 8px; color: #333; text-decoration: none; border-radius: 4px; }}
nav a.on {{ background: #e8eefb; font-weight: bold; }}
iframe {{ flex: 1; border: 0; }}
@media (max-width: 700px) {{
  body {{ flex-direction: column; }}
  nav {{ width: auto; border-right: 0; border-bottom: 1px solid #ddd; display: flex; overflow-x: auto; }}
  nav a {{ white-space: nowrap; }}
}}
</style></head><body>
<nav>{links}</nav>
<iframe id="view" src="{first}"></iframe>
<script>
const view = document.getElementById("view");
document.querySelectorAll("nav a").forEach(a => a.addEventListener("click", e => {{
  e.preventDefault();
  view.src = a.getAttribute("href");
  document.querySelectorAll("nav a").forEach(b => b.classList.remove("on"));
  a.classList.add("on");
}}));
document.querySelector("nav a").classList.add("on");
</script></body></html>
"""


def write_index(out: Path) -> None:
    found = [(n, t) for n, t in PAGES if (out / f"{n}.html").exists()]
    if not found:
        return
    links = "".join(f'<a href="{n}.html">{t}</a>' for n, t in found)
    path = out / "index.html"
    path.write_text(INDEX_HTML.format(links=links, first=f"{found[0][0]}.html"))
    print(f"wrote {path}")


def main() -> None:
    args = parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    results = args.results

    runs = read_csv(results / "runs.csv")
    if runs is not None:
        e1(runs, args.out)
        e2(runs, args.out)
        e3(runs, args.out)
        e8(runs, args.out)
    if (accuracy := read_csv(results / "accuracy.csv")) is not None:
        e8_accuracy(accuracy, args.out)
    if (load := read_csv(results / "e4.csv")) is not None:
        e4(load, args.out)
    if (steps := read_csv(results / "e6_steps.csv")) is not None:
        e6_steps(steps, args.out)
    if (latency := read_csv(results / "e6_latency.csv")) is not None:
        e6_latency(latency, args.out)
    if (cost := read_csv(results / "e7.csv")) is not None:
        e7(cost, args.out)
    if (summary := read_csv(results / "e5_summary.csv")) is not None:
        e5(summary, args.out)
    write_index(args.out)


if __name__ == "__main__":
    main()
