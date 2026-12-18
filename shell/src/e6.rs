//! E6: can a new attribute be added to a live collection, without rebuilding it?
use crate::bench::{
    CHECK_TIMEOUT_SECS, Design, ROUND_TIMEOUT_SECS, panel_counts, send_all, slowest_server_micros,
};
use crate::csv::{append_lines, ms};
use crate::green::wait_until_green;
use crate::load::{BATCH_SIZE, indexes_a, payload_a, payload_b, upload_points};
use crate::qdrant::{Qdrant, Result};
use facets_core::compare::{counts_match, expected_counts};
use facets_core::naming::field_name;
use facets_core::new_attribute::{NEW_ATTRIBUTE, add_new_attribute};
use facets_core::panel::{AttrStats, attribute_stats, distinct_pairs, products_in_page};
use facets_core::plan::{Scenario, plan_e2};
use facets_core::requests::page_field;
use facets_core::stats::summarize;
use facets_core::types::{MAX_LEVEL, Product};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

/// E6 has its own collections, so the other experiments keep their data as it is.
const COLLECTION_A: &str = "facets_e6_a";
const COLLECTION_B: &str = "facets_e6_b";

const STEPS_HEADER: &str =
    "design,step,client_duration_ms,server_duration_ms,products,changed_products,qdrant_version";
const LATENCY_HEADER: &str =
    "design,phase,request,client_latency_ms,server_latency_ms,qdrant_version";

/// The phases of a design's run. The first two happen while the attribute is being added.
const PHASES: [&str; 4] = ["write", "index", "before", "after"];
const WRITE: usize = 0;
const INDEX: usize = 1;
const BEFORE: usize = 2;
const AFTER: usize = 3;

/// Everything that both designs share.
struct Plan<'a> {
    version: String,
    /// The products of the page, as loaded at the start. Their ids are their positions.
    products: Vec<&'a Product>,
    /// The products that get a value for the new attribute, with their ids.
    changed: Vec<(usize, Product)>,
    /// The panel that is measured before, during and after.
    panel: Scenario,
    /// The new attribute alone, as a one-attribute panel. Its counts are the true ones.
    new_attribute: Scenario,
    repeats: usize,
    recreate: bool,
}

/// One timed request round.
struct Sample {
    phase: usize,
    client_micros: u64,
    server_micros: u64,
}

/// How long each step of adding the attribute took, in microseconds.
struct AddSteps {
    write: StepTime,
    /// Only design B has an index to build.
    index: Option<StepTime>,
}

/// One step, timed on our side and reported by Qdrant, in microseconds.
/// The client time includes the network. The server time is the work Qdrant did.
#[derive(Clone, Copy)]
struct StepTime {
    client: u64,
    server: u64,
}

pub async fn run_e6(
    qdrant: &Qdrant,
    all_products: &[Product],
    repeats: usize,
    recreate: bool,
    steps_path: &str,
    latency_path: &str,
) -> Result<()> {
    let version = qdrant.version().await?;
    let plan = make_plan(all_products, repeats, recreate, version)?;
    println!(
        "page {}: {} products, {} get the new attribute \"{NEW_ATTRIBUTE}\"",
        plan.panel.page.label(),
        plan.products.len(),
        plan.changed.len()
    );
    for design in [Design::A, Design::B] {
        run_design(qdrant, design, &plan, steps_path, latency_path).await?;
    }
    println!("collections {COLLECTION_A} and {COLLECTION_B} are left in place.");
    Ok(())
}

fn make_plan<'a>(
    all_products: &'a [Product],
    repeats: usize,
    recreate: bool,
    version: String,
) -> Result<Plan<'a>> {
    let panel = plan_e2(all_products)
        .into_iter()
        .find(|scenario| scenario.panel.len() == 10)
        .ok_or("no page for E6")?;
    let products = products_in_page(all_products, &panel.page);

    // One pass: `updated` is the whole page after the change. `changed` is only the
    // products that got a value, because only those need to be written again.
    let mut changed = Vec::new();
    let mut updated: Vec<Product> = Vec::new();
    for (id, product) in products.iter().enumerate() {
        let (copy, has_changed) = add_new_attribute(product);
        if has_changed {
            changed.push((id, copy.clone()));
        }
        updated.push(copy);
    }

    // The true counts of the new attribute come from the data, as in the other experiments.
    let updated_refs: Vec<&Product> = updated.iter().collect();
    let stats = attribute_stats(&updated_refs);
    let new_stats: AttrStats = stats
        .iter()
        .find(|attribute| attribute.name == NEW_ATTRIBUTE)
        .ok_or("the new attribute has no values")?
        .clone();
    let new_attribute = Scenario {
        label: "new attribute".to_string(),
        page: panel.page.clone(),
        page_size: panel.page_size,
        filters: Vec::new(),
        matching: panel.matching,
        panel: vec![new_stats],
        distinct_pairs: distinct_pairs(&stats),
    };

    Ok(Plan {
        version,
        products,
        changed,
        panel,
        new_attribute,
        repeats,
        recreate,
    })
}

async fn run_design(
    qdrant: &Qdrant,
    design: Design,
    plan: &Plan<'_>,
    steps_path: &str,
    latency_path: &str,
) -> Result<()> {
    let collection = collection_of(design);
    println!("--- design {} ---", design.label());

    // 1. Build the collection from scratch. This is the cost of "just rebuild it".
    let start = Instant::now();
    rebuild(qdrant, design, plan).await?;
    let rebuild_micros = start.elapsed().as_micros() as u64;
    println!("rebuild from scratch: {} ms", ms(rebuild_micros));

    // 2. The panel before the change.
    let panel_requests = design.requests(&plan.panel, false);
    let mut samples =
        time_rounds(qdrant, collection, &panel_requests, plan.repeats, BEFORE).await?;

    // 3. Add the attribute. Panel requests keep running while we do.
    let stop = AtomicBool::new(false);
    let phase = AtomicUsize::new(WRITE);
    let adding = async {
        let result = add_attribute(qdrant, design, plan, &phase).await;
        stop.store(true, Ordering::SeqCst);
        result
    };
    let sampling = sample_until_stopped(qdrant, collection, &panel_requests, &phase, &stop);
    let (steps, during) = tokio::join!(adding, sampling);
    let steps = steps?;
    samples.extend(during?);

    // 4. The panel after the change.
    let after = time_rounds(qdrant, collection, &panel_requests, plan.repeats, AFTER).await?;
    samples.extend(after);

    // 5. The new attribute itself: first the counts, then the speed.
    check_new_attribute(qdrant, design, plan).await?;
    let new_requests = design.requests(&plan.new_attribute, false);
    let new_samples = time_rounds(qdrant, collection, &new_requests, plan.repeats, AFTER).await?;

    save(
        design,
        plan,
        rebuild_micros,
        &steps,
        &samples,
        &new_samples,
        steps_path,
        latency_path,
    )?;
    print_summary(&steps, &samples);
    Ok(())
}

fn collection_of(design: Design) -> &'static str {
    match design {
        Design::A => COLLECTION_A,
        Design::B => COLLECTION_B,
    }
}

/// The fields design B indexes in E6: the category levels and the panel attributes.
fn indexes_b(panel: &Scenario) -> Vec<String> {
    let mut fields = Vec::new();
    for level in 1..=MAX_LEVEL {
        fields.push(page_field(level));
    }
    for attribute in &panel.panel {
        fields.push(field_name(&attribute.name));
    }
    fields
}

/// Creates the collection with its indexes, uploads the page, and waits for green.
async fn rebuild(qdrant: &Qdrant, design: Design, plan: &Plan<'_>) -> Result<()> {
    let name = collection_of(design);
    if qdrant.collection_exists(name).await? {
        if !plan.recreate {
            return Err(format!("{name} exists. Use --recreate to replace it.").into());
        }
        qdrant.delete_collection(name).await?;
    }
    qdrant.create_collection(name).await?;
    let indexes = match design {
        Design::A => indexes_a(),
        Design::B => indexes_b(&plan.panel),
    };
    for field in &indexes {
        qdrant.create_keyword_index(name, field).await?;
    }
    let mut entries = Vec::new();
    for (id, product) in plan.products.iter().enumerate() {
        entries.push((id, *product));
    }
    upload(qdrant, design, &entries).await?;
    wait_until_green(qdrant, name).await
}

/// Writes the products with the given ids. A point that exists is replaced.
/// Returns the time Qdrant says it spent, in microseconds.
async fn upload(qdrant: &Qdrant, design: Design, entries: &[(usize, &Product)]) -> Result<u64> {
    let payload = match design {
        Design::A => payload_a,
        Design::B => payload_b,
    };
    upload_points(qdrant, collection_of(design), entries, payload).await
}

/// Design B writes only the new field. Points with the same value are set together.
/// Returns the time Qdrant says it spent, in microseconds.
async fn write_new_field(qdrant: &Qdrant, plan: &Plan<'_>) -> Result<u64> {
    let mut ids_by_value: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (id, product) in &plan.changed {
        for (name, value) in &product.attributes {
            if name == NEW_ATTRIBUTE {
                ids_by_value.entry(value.clone()).or_default().push(*id);
            }
        }
    }

    let field = field_name(NEW_ATTRIBUTE);
    let mut server_micros = 0;
    for (value, ids) in &ids_by_value {
        for batch in ids.chunks(BATCH_SIZE) {
            let payload = json!({ field.clone(): value });
            server_micros += qdrant.set_payload(COLLECTION_B, batch, payload).await?;
        }
    }
    Ok(server_micros)
}

/// The change itself. Design A only writes. Design B writes, then builds an index.
async fn add_attribute(
    qdrant: &Qdrant,
    design: Design,
    plan: &Plan<'_>,
    phase: &AtomicUsize,
) -> Result<AddSteps> {
    let name = collection_of(design);

    phase.store(WRITE, Ordering::SeqCst);
    let start = Instant::now();
    // Design A must send the whole attribute list of each point again, because a list cannot
    // be appended to. Design B only sets the new field.
    let server = match design {
        Design::A => {
            let mut entries = Vec::new();
            for (id, product) in &plan.changed {
                entries.push((*id, product));
            }
            upload(qdrant, design, &entries).await?
        }
        Design::B => write_new_field(qdrant, plan).await?,
    };
    let write = StepTime {
        client: start.elapsed().as_micros() as u64,
        server,
    };
    println!(
        "write: {} ms on our clock, {} ms on the server",
        ms(write.client),
        ms(write.server)
    );

    phase.store(INDEX, Ordering::SeqCst);
    let mut index = None;
    if let Design::B = design {
        let start = Instant::now();
        let server = qdrant
            .create_keyword_index(name, &field_name(NEW_ATTRIBUTE))
            .await?;
        let step = StepTime {
            client: start.elapsed().as_micros() as u64,
            server,
        };
        println!(
            "create index: {} ms on our clock, {} ms on the server",
            ms(step.client),
            ms(step.server)
        );
        index = Some(step);
    }

    // Nothing to wait for: both calls return when the change is applied.
    // This one look at the status only warns if that turns out to be wrong.
    let status = qdrant.status(name).await?;
    if status != "green" {
        println!("warning: the collection is {status} right after the change");
    }
    Ok(AddSteps { write, index })
}

/// Warm-up round, then the timed rounds. Any error stops the run.
async fn time_rounds(
    qdrant: &Qdrant,
    collection: &str,
    requests: &[facets_core::requests::FacetRequest],
    repeats: usize,
    phase: usize,
) -> Result<Vec<Sample>> {
    wait_until_green(qdrant, collection).await?;
    send_all(qdrant, collection, requests, ROUND_TIMEOUT_SECS).await?;
    let mut samples = Vec::new();
    for _ in 0..repeats {
        samples.push(one_round(qdrant, collection, requests, phase).await?);
    }
    Ok(samples)
}

/// Sends the requests again and again until `stop` is set.
async fn sample_until_stopped(
    qdrant: &Qdrant,
    collection: &str,
    requests: &[facets_core::requests::FacetRequest],
    phase: &AtomicUsize,
    stop: &AtomicBool,
) -> Result<Vec<Sample>> {
    let mut samples = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        let current = phase.load(Ordering::SeqCst);
        samples.push(one_round(qdrant, collection, requests, current).await?);
    }
    Ok(samples)
}

async fn one_round(
    qdrant: &Qdrant,
    collection: &str,
    requests: &[facets_core::requests::FacetRequest],
    phase: usize,
) -> Result<Sample> {
    let start = Instant::now();
    let answers = send_all(qdrant, collection, requests, ROUND_TIMEOUT_SECS).await?;
    Ok(Sample {
        phase,
        client_micros: start.elapsed().as_micros() as u64,
        server_micros: slowest_server_micros(&answers),
    })
}

/// The exact counts of the new attribute must match the data.
async fn check_new_attribute(qdrant: &Qdrant, design: Design, plan: &Plan<'_>) -> Result<()> {
    let requests = design.requests(&plan.new_attribute, true);
    let answers = send_all(qdrant, collection_of(design), &requests, CHECK_TIMEOUT_SECS).await?;
    let got = panel_counts(design, answers, &plan.new_attribute);
    let expected = expected_counts(&plan.new_attribute.panel);
    if !counts_match(&expected, &got) {
        return Err(format!(
            "design {} gives wrong counts for the new attribute",
            design.label()
        )
        .into());
    }
    println!("new attribute counts are right");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn save(
    design: Design,
    plan: &Plan<'_>,
    rebuild_micros: u64,
    steps: &AddSteps,
    panel_samples: &[Sample],
    new_samples: &[Sample],
    steps_path: &str,
    latency_path: &str,
) -> Result<()> {
    let label = design.label();
    let products = plan.products.len();
    let changed = plan.changed.len();
    let version = &plan.version;
    let mut step_lines = Vec::new();
    let mut add_step = |name: &str, client: u64, server: Option<u64>| {
        let server_text = server.map(ms).unwrap_or_default();
        step_lines.push(format!(
            "{label},{name},{},{server_text},{products},{changed},{version}",
            ms(client)
        ));
    };
    add_step("rebuild", rebuild_micros, None);
    add_step("write", steps.write.client, Some(steps.write.server));
    let mut total = steps.write;
    if let Some(index) = steps.index {
        add_step("create_index", index.client, Some(index.server));
        total.client += index.client;
        total.server += index.server;
    }
    add_step("add_total", total.client, Some(total.server));
    append_lines(steps_path, STEPS_HEADER, &step_lines)?;

    let mut latency_lines = Vec::new();
    for (request, samples) in [("panel", panel_samples), ("new_attribute", new_samples)] {
        for sample in samples {
            latency_lines.push(format!(
                "{label},{},{request},{},{},{version}",
                PHASES[sample.phase],
                ms(sample.client_micros),
                ms(sample.server_micros)
            ));
        }
    }
    append_lines(latency_path, LATENCY_HEADER, &latency_lines)?;
    Ok(())
}

/// The median server time of the panel in each phase.
fn print_summary(steps: &AddSteps, samples: &[Sample]) {
    let index = steps.index.unwrap_or(StepTime {
        client: 0,
        server: 0,
    });
    println!(
        "adding took {} ms on our clock, {} ms on the server",
        ms(steps.write.client + index.client),
        ms(steps.write.server + index.server)
    );
    for (phase, name) in PHASES.iter().enumerate() {
        let times: Vec<u64> = samples
            .iter()
            .filter(|sample| sample.phase == phase)
            .map(|sample| sample.server_micros)
            .collect();
        match summarize(&times) {
            Some(summary) => println!(
                "panel {name:<7} {:>4} rounds, server p50 {} ms, max {} ms",
                times.len(),
                ms(summary.p50),
                ms(summary.max)
            ),
            None => println!("panel {name:<7}    0 rounds (too short to sample)"),
        }
    }
}
