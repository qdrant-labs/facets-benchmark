//! E4: what do the extra requests of designs B and C cost the server, and how many shoppers can each design serve?
use crate::bench::{DESIGNS, Design, ROUND_TIMEOUT_SECS, send_all, slowest_server_micros};
use crate::csv::{append_lines, ms};
use crate::green::wait_until_green;
use crate::qdrant::{Qdrant, Result, is_timeout};
use facets_core::load_levels::{E4_LEVELS, highest_fine_level};
use facets_core::metrics::series;
use facets_core::plan::plan_e2;
use facets_core::requests::FacetRequest;
use facets_core::shared_fields::Assignment;
use facets_core::stats::summarize;
use facets_core::types::Product;
use std::sync::Arc;
use std::time::{Duration, Instant};

const HEADER: &str = "design,shoppers,seconds,panels,panels_per_second,client_p50_ms,client_p95_ms,client_p99_ms,server_p50_ms,cpu_seconds,cpu_ms_per_panel,throttled_periods,status,qdrant_version";

/// One finished panel: all the requests that one page view needs.
struct Panel {
    client_micros: u64,
    /// The slowest request of the panel, as Qdrant reports it.
    server_micros: u64,
}

/// How long we wait for the cluster to publish a new reading, at most.
const MAX_SCRAPE_WAIT_SECS: u64 = 120;
const SCRAPE_POLL_SECS: u64 = 2;

/// The CPU counters of the Qdrant container, from `/sys_metrics`. Both only ever grow.
#[derive(Clone, Copy)]
struct Cpu {
    /// CPU seconds used by the container, all threads added up.
    seconds: f64,
    /// Scheduling periods in which the container hit its CPU limit and was paused.
    throttled_periods: f64,
}

/// What a level cost, from two readings.
struct CpuUsed {
    seconds: f64,
    throttled_periods: f64,
}

/// What one shopper did until the time was up.
struct ShopperResult {
    panels: Vec<Panel>,
    timed_out: bool,
    /// The text of an error that is not a timeout.
    failure: Option<String>,
}

/// All shoppers of one level together.
struct Level {
    shoppers: usize,
    panels: Vec<Panel>,
    seconds: f64,
    timed_out: bool,
}

/// Reads the counters now. The cluster only refreshes them now and then, so this can be old.
async fn read_cpu(qdrant: &Qdrant) -> Result<Cpu> {
    let text = qdrant.sys_metrics().await?;
    let pick = |name: &str, needs: &[&str]| -> Result<f64> {
        let mut total = 0.0;
        let mut found = 0;
        for line in series(&text, name) {
            if needs.iter().all(|label| line.labels.contains(label)) {
                total += line.value;
                found += 1;
            }
        }
        if found == 0 {
            return Err(format!("no series of {name} for the qdrant container").into());
        }
        Ok(total)
    };
    Ok(Cpu {
        seconds: pick(
            "container_cpu_usage_seconds_total",
            &["container=\"qdrant\"", "cpu=\"total\""],
        )?,
        throttled_periods: pick(
            "container_cpu_cfs_throttled_periods_total",
            &["container=\"qdrant\""],
        )?,
    })
}

/// Waits until the cluster publishes a reading newer than the one we have, then returns it.
/// A new reading was taken after we asked, so it includes everything that ran before that.
/// If none comes in time, the last reading is used and we say so.
async fn read_cpu_after_refresh(qdrant: &Qdrant) -> Result<Cpu> {
    let old = read_cpu(qdrant).await?;
    let start = Instant::now();
    while start.elapsed().as_secs() < MAX_SCRAPE_WAIT_SECS {
        tokio::time::sleep(Duration::from_secs(SCRAPE_POLL_SECS)).await;
        let now = read_cpu(qdrant).await?;
        if now.seconds != old.seconds {
            return Ok(now);
        }
    }
    println!("warning: /sys_metrics showed no new CPU reading in {MAX_SCRAPE_WAIT_SECS} s");
    Ok(old)
}

pub async fn run_e4(
    qdrant: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    seconds: u64,
    out_path: &str,
) -> Result<()> {
    let version = qdrant.version().await?;
    let scenario = plan_e2(products)
        .into_iter()
        .find(|scenario| scenario.panel.len() == 10)
        .ok_or("no page for E4")?;
    println!(
        "page {}: {} products, panel of 10, {seconds} s per level",
        scenario.page.label(),
        scenario.page_size
    );
    // Cloud only. Without it the run still works, with empty CPU columns.
    let cpu_works = match read_cpu(qdrant).await {
        Ok(_) => true,
        Err(error) => {
            println!("warning: no CPU numbers, /sys_metrics did not work: {error}");
            false
        }
    };
    println!(
        "{:<6} {:>8} {:>8} {:>10} {:>10} {:>10} {:>10} {:>12}",
        "design", "shoppers", "panels", "panels/s", "p50 ms", "p95 ms", "p99 ms", "cpu ms/panel"
    );

    for design in DESIGNS {
        let requests = Arc::new(design.requests(&scenario, assignment, false));
        wait_until_green(qdrant, design.collection()).await?;
        // Warm-up: one panel, not recorded.
        send_all(qdrant, design.collection(), &requests, ROUND_TIMEOUT_SECS).await?;

        let mut p95_by_level = Vec::new();
        // The reading after one level is the reading before the next, because nothing runs between.
        let mut before = if cpu_works {
            Some(read_cpu_after_refresh(qdrant).await?)
        } else {
            None
        };
        for shoppers in E4_LEVELS {
            let level = run_level(qdrant, design, &requests, shoppers, seconds).await?;
            let mut used = None;
            if let Some(start) = before {
                let end = read_cpu_after_refresh(qdrant).await?;
                used = Some(CpuUsed {
                    seconds: end.seconds - start.seconds,
                    throttled_periods: end.throttled_periods - start.throttled_periods,
                });
                before = Some(end);
            }
            let p95 = print_and_save(design, &level, used.as_ref(), &version, out_path)?;
            if level.timed_out {
                println!(
                    "design {}: a request timed out, no higher levels",
                    design.label()
                );
                break;
            }
            if let Some(p95) = p95 {
                p95_by_level.push((shoppers, p95));
            }
        }
        if let Some(best) = highest_fine_level(&p95_by_level) {
            println!(
                "design {}: p95 stays within 2x of one shopper up to {best} shoppers",
                design.label()
            );
        }
    }
    Ok(())
}

/// Every shopper sends a panel, waits for the answer, and sends the next one at once.
async fn run_level(
    qdrant: &Qdrant,
    design: Design,
    requests: &Arc<Vec<FacetRequest>>,
    shoppers: usize,
    seconds: u64,
) -> Result<Level> {
    wait_until_green(qdrant, design.collection()).await?;
    let start = Instant::now();
    let deadline = start + Duration::from_secs(seconds);
    let mut handles = Vec::new();
    for _ in 0..shoppers {
        handles.push(tokio::spawn(shopper(
            qdrant.clone(),
            design.collection(),
            requests.clone(),
            deadline,
        )));
    }

    let mut level = Level {
        shoppers,
        panels: Vec::new(),
        seconds: 0.0,
        timed_out: false,
    };
    for handle in handles {
        let result = handle.await?;
        if let Some(text) = result.failure {
            return Err(format!("a request failed: {text}").into());
        }
        level.timed_out |= result.timed_out;
        level.panels.extend(result.panels);
    }
    level.seconds = start.elapsed().as_secs_f64();
    Ok(level)
}

async fn shopper(
    qdrant: Qdrant,
    collection: &'static str,
    requests: Arc<Vec<FacetRequest>>,
    deadline: Instant,
) -> ShopperResult {
    let mut result = ShopperResult {
        panels: Vec::new(),
        timed_out: false,
        failure: None,
    };
    while Instant::now() < deadline {
        let start = Instant::now();
        match send_all(&qdrant, collection, &requests, ROUND_TIMEOUT_SECS).await {
            Ok(answers) => result.panels.push(Panel {
                client_micros: start.elapsed().as_micros() as u64,
                server_micros: slowest_server_micros(&answers),
            }),
            Err(error) if is_timeout(error.as_ref()) => {
                result.timed_out = true;
                break;
            }
            Err(error) => {
                result.failure = Some(error.to_string());
                break;
            }
        }
    }
    result
}

/// Prints one line, appends one row, and returns the client p95 if there were panels.
fn print_and_save(
    design: Design,
    level: &Level,
    used: Option<&CpuUsed>,
    version: &str,
    out_path: &str,
) -> Result<Option<u64>> {
    let client: Vec<u64> = level.panels.iter().map(|p| p.client_micros).collect();
    let server: Vec<u64> = level.panels.iter().map(|p| p.server_micros).collect();
    let status = if level.timed_out { "timeout" } else { "ok" };

    // CPU columns: seconds in the level, milliseconds per panel, throttled periods.
    let (cpu_seconds, cpu_ms_per_panel, throttled) = match used {
        Some(used) if !level.panels.is_empty() => (
            format!("{:.2}", used.seconds),
            format!("{:.1}", used.seconds * 1000.0 / level.panels.len() as f64),
            format!("{:.0}", used.throttled_periods),
        ),
        Some(used) => (
            format!("{:.2}", used.seconds),
            String::new(),
            format!("{:.0}", used.throttled_periods),
        ),
        None => (String::new(), String::new(), String::new()),
    };

    let (Some(client_summary), Some(server_summary)) = (summarize(&client), summarize(&server))
    else {
        // No panel finished: the very first request timed out.
        let line = format!(
            "{},{},{:.1},0,,,,,,{cpu_seconds},,{throttled},{status},{version}",
            design.label(),
            level.shoppers,
            level.seconds
        );
        append_lines(out_path, HEADER, &[line])?;
        return Ok(None);
    };

    let per_second = level.panels.len() as f64 / level.seconds;
    println!(
        "{:<6} {:>8} {:>8} {:>10.2} {:>10} {:>10} {:>10} {:>12}",
        design.label(),
        level.shoppers,
        level.panels.len(),
        per_second,
        ms(client_summary.p50),
        ms(client_summary.p95),
        ms(client_summary.p99),
        if cpu_ms_per_panel.is_empty() {
            "-"
        } else {
            &cpu_ms_per_panel
        },
    );
    let line = format!(
        "{},{},{:.1},{},{:.2},{},{},{},{},{cpu_seconds},{cpu_ms_per_panel},{throttled},{status},{version}",
        design.label(),
        level.shoppers,
        level.seconds,
        level.panels.len(),
        per_second,
        ms(client_summary.p50),
        ms(client_summary.p95),
        ms(client_summary.p99),
        ms(server_summary.p50),
    );
    append_lines(out_path, HEADER, &[line])?;
    Ok(Some(client_summary.p95))
}
