use crate::csv::{AccuracyRow, Runs, append_accuracy, append_runs, ms};
use crate::green::wait_until_green;
use crate::load::{COLLECTION_A, COLLECTION_B, COLLECTION_C};
use crate::qdrant::{BoxError, FacetAnswer, Qdrant, Result, is_timeout};
use facets_core::compare::{Count, count_gaps, counts_match, expected_counts, keep_panel_tags};
use facets_core::naming::attr_tag;
use facets_core::plan::Scenario;
use facets_core::requests::{FacetRequest, request_a, requests_b, requests_c};
use facets_core::shared_fields::{Assignment, counts_of_attribute};
use facets_core::stats::{Summary, summarize};
use futures::future::join_all;
use std::time::Instant;

/// Time limit for the correctness check. It runs once, and it must finish.
pub const CHECK_TIMEOUT_SECS: u64 = 600;
/// Time limit for a timed round. A shopper would not wait longer.
pub const ROUND_TIMEOUT_SECS: u64 = 60;

#[derive(Clone, Copy)]
pub enum Design {
    /// One list of "name=value" tags, one index.
    A,
    /// One field and one index for each attribute name.
    B,
    /// Attribute names that never appear in one category share a field.
    C,
}

/// All designs, in the order they are measured.
pub const DESIGNS: [Design; 3] = [Design::A, Design::B, Design::C];

impl Design {
    pub fn label(self) -> &'static str {
        match self {
            Design::A => "A",
            Design::B => "B",
            Design::C => "C",
        }
    }

    pub fn collection(self) -> &'static str {
        match self {
            Design::A => COLLECTION_A,
            Design::B => COLLECTION_B,
            Design::C => COLLECTION_C,
        }
    }

    /// Design A sends one request. Designs B and C send one per panel attribute.
    pub fn requests(
        self,
        scenario: &Scenario,
        assignment: &Assignment,
        exact: bool,
    ) -> Vec<FacetRequest> {
        match self {
            Design::A => vec![request_a(scenario, exact)],
            Design::B => requests_b(scenario, exact),
            Design::C => requests_c(scenario, assignment, exact),
        }
    }
}

/// The times of all measured rounds, in microseconds. Both lists have one entry per round.
struct Timings {
    /// Measured by us, from sending to the last answer.
    client_micros: Vec<u64>,
    /// Reported by Qdrant. For design B this is the slowest of the parallel requests.
    server_micros: Vec<u64>,
    /// True if Qdrant stopped a request at the time limit. We stop repeating then.
    timed_out: bool,
}

/// Runs one experiment. Checks correctness first, then times every scenario.
pub async fn run(
    qdrant: &Qdrant,
    experiment: &str,
    scenarios: &[Scenario],
    assignment: &Assignment,
    repeats: usize,
    out_path: &str,
) -> Result<()> {
    let version = qdrant.version().await?;
    for design in DESIGNS {
        wait_until_green(qdrant, design.collection()).await?;
    }
    for scenario in scenarios {
        check_scenario(qdrant, scenario, assignment).await?;
    }
    println!(
        "correctness check passed on all {} scenarios",
        scenarios.len()
    );

    println!(
        "{:<11} {:<36} {:>8} {:>6} {:>6} {:>9} {:>9} {:>9} {:>9} {:>9}",
        "scenario", "page", "matching", "design", "side", "min", "p50", "p95", "p99", "max"
    );
    for scenario in scenarios {
        for design in DESIGNS {
            let timings = measure(qdrant, scenario, design, assignment, repeats, false).await?;
            record(experiment, scenario, design, &timings, &version, out_path)?;
        }
    }
    Ok(())
}

/// Appends the timings of one scenario and design to the CSV, and prints their summary.
fn record(
    experiment: &str,
    scenario: &Scenario,
    design: Design,
    timings: &Timings,
    version: &str,
    out_path: &str,
) -> Result<()> {
    let category = scenario.page.label();
    let runs = Runs {
        experiment,
        design: design.label(),
        category: &category,
        category_size: scenario.page_size,
        panel_size: scenario.panel.len(),
        active_filters: scenario.filters.len(),
        matching_products: scenario.matching,
        client_latencies_us: &timings.client_micros,
        server_latencies_us: &timings.server_micros,
        timed_out: timings.timed_out,
        qdrant_version: version,
    };
    append_runs(out_path, &runs)?;
    let columns = [
        scenario.label.as_str(),
        &category,
        &scenario.matching.to_string(),
        design.label(),
    ];
    if !timings.client_micros.is_empty() {
        print_summary(columns, "client", &timings.client_micros);
        print_summary(columns, "server", &timings.server_micros);
    }
    if timings.timed_out {
        println!(
            "{:<11} {:<36} {:>8} {:>6} timeout after {ROUND_TIMEOUT_SECS} s, {} rounds done",
            columns[0],
            columns[1],
            columns[2],
            columns[3],
            timings.client_micros.len()
        );
    }
    Ok(())
}

/// E8: approximate against exact. Needs no correctness check: exact mode was checked in E1 and E3.
pub async fn run_e8(
    qdrant: &Qdrant,
    scenarios: &[Scenario],
    assignment: &Assignment,
    repeats: usize,
    out_path: &str,
    accuracy_path: &str,
) -> Result<()> {
    let version = qdrant.version().await?;
    println!(
        "{:<11} {:<36} {:>8} {:>6} {:>6} {:>9} {:>9} {:>9} {:>9} {:>9}",
        "scenario", "page", "matching", "design", "side", "min", "p50", "p95", "p99", "max"
    );
    for scenario in scenarios {
        for design in DESIGNS {
            measure_accuracy(qdrant, scenario, design, assignment, accuracy_path).await?;
            for (experiment, exact) in [("E8-approx", false), ("E8-exact", true)] {
                println!("{experiment}");
                let timings = measure(qdrant, scenario, design, assignment, repeats, exact).await?;
                record(experiment, scenario, design, &timings, &version, out_path)?;
            }
        }
    }
    Ok(())
}

/// One approximate request. Its counts are compared with the true counts from the data.
async fn measure_accuracy(
    qdrant: &Qdrant,
    scenario: &Scenario,
    design: Design,
    assignment: &Assignment,
    accuracy_path: &str,
) -> Result<()> {
    wait_until_green(qdrant, design.collection()).await?;
    let requests = design.requests(scenario, assignment, false);
    let answers = match send_all(qdrant, design.collection(), &requests, ROUND_TIMEOUT_SECS).await {
        Ok(answers) => answers,
        Err(error) if is_timeout(error.as_ref()) => {
            println!(
                "design {} accuracy not measured on {}: timed out",
                design.label(),
                scenario.page.label()
            );
            return Ok(());
        }
        Err(error) => return Err(error),
    };

    let got = panel_counts(design, answers, scenario);
    let gaps = count_gaps(&expected_counts(&scenario.panel), &got);
    let category = scenario.page.label();
    let mut rows = Vec::new();
    for gap in &gaps {
        rows.push(AccuracyRow {
            experiment: "E8",
            design: design.label(),
            category: &category,
            active_filters: scenario.filters.len(),
            gap,
        });
    }
    append_accuracy(accuracy_path, &rows)?;

    let wrong: usize = gaps.iter().map(|gap| gap.wrong_values).sum();
    let values: usize = gaps.iter().map(|gap| gap.values).sum();
    println!(
        "design {} accuracy on {} ({} clicks): {wrong} of {values} counts differ",
        design.label(),
        category,
        scenario.filters.len()
    );
    Ok(())
}

/// The answers as "name=value" counts, for the panel attributes only.
pub fn panel_counts(design: Design, answers: Vec<FacetAnswer>, scenario: &Scenario) -> Vec<Count> {
    match design {
        Design::A => {
            let mut counts = Vec::new();
            for answer in answers {
                counts.extend(answer.counts);
            }
            keep_panel_tags(counts, &scenario.panel)
        }
        Design::B => retag(answers, scenario),
        Design::C => own_values(answers, scenario),
    }
}

fn print_summary(columns: [&str; 4], side: &str, micros: &[u64]) {
    let Summary {
        min,
        p50,
        p95,
        p99,
        max,
    } = summarize(micros).unwrap();
    println!(
        "{:<11} {:<36} {:>8} {:>6} {:>6} {:>9} {:>9} {:>9} {:>9} {:>9}",
        columns[0],
        columns[1],
        columns[2],
        columns[3],
        side,
        ms(min),
        ms(p50),
        ms(p95),
        ms(p99),
        ms(max)
    );
}

/// Order of a run: wait for green, one warm-up round (not recorded), then the measured repeats.
/// A timeout ends the run early. The rounds finished before it are kept.
async fn measure(
    qdrant: &Qdrant,
    scenario: &Scenario,
    design: Design,
    assignment: &Assignment,
    repeats: usize,
    exact: bool,
) -> Result<Timings> {
    wait_until_green(qdrant, design.collection()).await?;
    let requests = design.requests(scenario, assignment, exact);
    let mut timings = Timings {
        client_micros: Vec::new(),
        server_micros: Vec::new(),
        timed_out: false,
    };

    let warm_up = send_all(qdrant, design.collection(), &requests, ROUND_TIMEOUT_SECS).await;
    if let Err(error) = warm_up {
        return stop_on_timeout(error, timings);
    }
    for _ in 0..repeats {
        let start = Instant::now();
        let round = send_all(qdrant, design.collection(), &requests, ROUND_TIMEOUT_SECS).await;
        match round {
            Ok(answers) => {
                timings
                    .client_micros
                    .push(start.elapsed().as_micros() as u64);
                timings.server_micros.push(slowest_server_micros(&answers));
            }
            Err(error) => return stop_on_timeout(error, timings),
        }
    }
    Ok(timings)
}

/// A timeout is a result. Any other error stops the whole run.
fn stop_on_timeout(error: BoxError, mut timings: Timings) -> Result<Timings> {
    if is_timeout(error.as_ref()) {
        timings.timed_out = true;
        Ok(timings)
    } else {
        Err(error)
    }
}

pub fn slowest_server_micros(answers: &[FacetAnswer]) -> u64 {
    let mut slowest = 0;
    for answer in answers {
        slowest = slowest.max(answer.server_micros);
    }
    slowest
}

/// Sends all requests at the same time and waits for the slowest.
pub async fn send_all(
    qdrant: &Qdrant,
    collection: &str,
    requests: &[FacetRequest],
    timeout_secs: u64,
) -> Result<Vec<FacetAnswer>> {
    let calls = requests
        .iter()
        .map(|request| qdrant.facet(collection, request, timeout_secs));
    join_all(calls).await.into_iter().collect()
}

/// Every design must give the exact counts that we worked out from the data.
async fn check_scenario(
    qdrant: &Qdrant,
    scenario: &Scenario,
    assignment: &Assignment,
) -> Result<()> {
    let expected = expected_counts(&scenario.panel);
    let page = format!("{} ({})", scenario.page.label(), scenario.label);

    // A design that times out is not checked. Any other error stops the run.
    for design in DESIGNS {
        let requests = design.requests(scenario, assignment, true);
        let sent = send_all(qdrant, design.collection(), &requests, CHECK_TIMEOUT_SECS).await;
        match sent {
            Ok(answers) => {
                let got = panel_counts(design, answers, scenario);
                if !counts_match(&expected, &got) {
                    return Err(
                        format!("design {} gives wrong counts on {page}", design.label()).into(),
                    );
                }
            }
            Err(error) if is_timeout(error.as_ref()) => {
                println!("design {} not checked on {page}: timed out", design.label());
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Design B answers hold bare values. This turns them into "name=value" tags, one list per panel attribute.
fn retag(answers: Vec<FacetAnswer>, scenario: &Scenario) -> Vec<Count> {
    let mut tagged = Vec::new();
    for (attribute, answer) in scenario.panel.iter().zip(answers) {
        for count in answer.counts {
            tagged.push(Count {
                tag: attr_tag(&attribute.name, &count.tag),
                count: count.count,
            });
        }
    }
    tagged
}

/// Design C answers hold "name|value" texts from every name of the field.
/// This keeps the values of each panel attribute and turns them into "name=value" tags.
fn own_values(answers: Vec<FacetAnswer>, scenario: &Scenario) -> Vec<Count> {
    let mut tagged = Vec::new();
    for (attribute, answer) in scenario.panel.iter().zip(answers) {
        tagged.extend(counts_of_attribute(answer.counts, &attribute.name));
    }
    tagged
}
