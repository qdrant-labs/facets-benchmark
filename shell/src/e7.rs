//! E7: what do many payload indexes cost, in memory and in indexing time?
use crate::csv::{append_lines, ms};
use crate::green::wait_until_green;
use crate::load::{payload_a, payload_b, payload_c, upload_points};
use crate::qdrant::{Qdrant, Result, is_timeout};
use facets_core::index_cost::{E7_STEPS, attributes_by_coverage};
use facets_core::naming::field_name;
use facets_core::requests::{ATTRS_FIELD, page_field};
use facets_core::shared_fields::Assignment;
use facets_core::types::{MAX_LEVEL, Product};
use serde_json::Value;
use std::time::{Duration, Instant};

const COLLECTION_A: &str = "facets_e7_a";
const COLLECTION_B: &str = "facets_e7_b";
const COLLECTION_C: &str = "facets_e7_c";

const HEADER: &str = "design,indexes,step_client_time_ms,step_server_time_ms,total_client_time_ms,total_server_time_ms,allocated_bytes,resident_bytes,allocated_delta_bytes,resident_delta_bytes,status,qdrant_version";

/// Memory is read this many times, a few seconds apart. We keep the middle value.
const MEMORY_READS: usize = 3;
const MEMORY_PAUSE_SECS: u64 = 3;
/// After a delete, we look at the resident memory up to this many times, 3 seconds apart,
/// and stop when it changes by less than 100 MB between two looks.
const FREE_MEMORY_TRIES: usize = 60;
const FREE_MEMORY_STEADY_BYTES: u64 = 100_000_000;

/// Which designs a run covers.
#[derive(Clone, Copy)]
pub struct Designs {
    pub a: bool,
    pub b: bool,
    pub c: bool,
}

impl Designs {
    /// `--design a`, `--design b` or `--design c`, and all three when the flag is missing.
    pub fn from_flag(flag: Option<String>) -> Result<Designs> {
        let one = |a, b, c| Ok(Designs { a, b, c });
        match flag.as_deref() {
            None => one(true, true, true),
            Some("a") | Some("A") => one(true, false, false),
            Some("b") | Some("B") => one(false, true, false),
            Some("c") | Some("C") => one(false, false, true),
            Some(other) => Err(format!("--design is a, b or c, not {other}").into()),
        }
    }
}

/// What the node reports about its memory, in bytes.
#[derive(Clone, Copy)]
struct Memory {
    /// Bytes the program has allocated. This is the main number.
    allocated: u64,
    /// Bytes of physical memory in use.
    resident: u64,
}

/// One line of the result file.
struct Row {
    design: &'static str,
    indexes: usize,
    /// Index time of this step: on our clock, and as Qdrant reports it. The server time is
    /// None if the step ended in an error, because then Qdrant gave no total.
    step_client_micros: u64,
    step_server_micros: Option<u64>,
    /// The same, added up over all steps so far.
    total_client_micros: u64,
    total_server_micros: u64,
    memory: Memory,
    baseline: Memory,
    /// "ok", "refused" or "timeout". The last two end the steps of that design.
    status: &'static str,
}

pub async fn run_e7(
    qdrant: &Qdrant,
    node: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    designs: Designs,
    recreate: bool,
    out_path: &str,
) -> Result<()> {
    let version = qdrant.version().await?;
    println!("memory comes from /telemetry of the node that answers on the node address");

    if designs.a {
        run_a(qdrant, node, products, recreate, out_path, &version).await?;
        free_memory(qdrant, node, COLLECTION_A).await?;
    }
    if designs.b {
        run_b(qdrant, node, products, recreate, out_path, &version).await?;
        free_memory(qdrant, node, COLLECTION_B).await?;
    }
    if designs.c {
        run_c(
            qdrant, node, products, assignment, recreate, out_path, &version,
        )
        .await?;
        println!("collection {COLLECTION_C} is left in place.");
    }
    Ok(())
}

/// Deletes a collection, so that the next design starts without its memory.
/// Then waits until the memory of the node stops changing. Qdrant refuses writes
/// when the resident memory is above its quota, and a big collection takes a while to give it back.
async fn free_memory(qdrant: &Qdrant, node: &Qdrant, name: &str) -> Result<()> {
    qdrant.delete_collection(name).await?;
    let mut last = node.memory().await?.1;
    for _ in 0..FREE_MEMORY_TRIES {
        tokio::time::sleep(Duration::from_secs(MEMORY_PAUSE_SECS)).await;
        let now = node.memory().await?.1;
        let change = now.abs_diff(last);
        last = now;
        if change < FREE_MEMORY_STEADY_BYTES {
            break;
        }
    }
    println!(
        "deleted {name}, resident memory is now {} MB",
        last / 1_000_000
    );
    Ok(())
}

async fn run_a(
    qdrant: &Qdrant,
    node: &Qdrant,
    products: &[Product],
    recreate: bool,
    out_path: &str,
    version: &str,
) -> Result<()> {
    println!("--- design A: one index on the attribute list ---");
    prepare(qdrant, COLLECTION_A, products, recreate, &payload_a).await?;
    let baseline = read_memory(node).await?;
    let mut rows = vec![ok_row("A", 0, (0, 0), baseline, baseline)];
    let start = Instant::now();
    let server_micros = qdrant
        .create_keyword_index(COLLECTION_A, ATTRS_FIELD)
        .await?;
    let micros = start.elapsed().as_micros() as u64;
    wait_until_green(qdrant, COLLECTION_A).await?;
    let memory = read_memory(node).await?;
    rows.push(ok_row("A", 1, (micros, server_micros), memory, baseline));
    save(out_path, &rows, version)
}

async fn run_b(
    qdrant: &Qdrant,
    node: &Qdrant,
    products: &[Product],
    recreate: bool,
    out_path: &str,
    version: &str,
) -> Result<()> {
    println!("--- design B: one index per attribute ---");
    prepare(qdrant, COLLECTION_B, products, recreate, &payload_b).await?;
    let baseline = read_memory(node).await?;
    let mut rows = vec![ok_row("B", 0, (0, 0), baseline, baseline)];
    let names = attributes_by_coverage(products);
    let mut done = 0;
    let mut total_client_micros = 0;
    let mut total_server_micros = 0;
    for step in E7_STEPS {
        if step > names.len() {
            println!("only {} attributes, so no step at {step}", names.len());
            break;
        }
        wait_until_green(qdrant, COLLECTION_B).await?;
        let start = Instant::now();
        let outcome = create_indexes(qdrant, &names[done..step]).await;
        let step_client_micros = start.elapsed().as_micros() as u64;
        total_client_micros += step_client_micros;
        let mut step_server_micros = None;
        let status = match outcome {
            Ok(server_micros) => {
                step_server_micros = Some(server_micros);
                total_server_micros += server_micros;
                "ok"
            }
            Err(error) if is_timeout(error.as_ref()) => "timeout",
            Err(error) => {
                println!("Qdrant refused an index: {error}");
                "refused"
            }
        };
        wait_until_green(qdrant, COLLECTION_B).await?;
        let memory = read_memory(node).await?;
        rows.push(Row {
            design: "B",
            indexes: step,
            step_client_micros,
            step_server_micros,
            total_client_micros,
            total_server_micros,
            memory,
            baseline,
            status,
        });
        println!(
            "{step} indexes: step {} ms on our clock, {} ms on the server, memory +{} MB",
            ms(step_client_micros),
            step_server_micros.map(ms).unwrap_or("-".to_string()),
            (memory.allocated as i64 - baseline.allocated as i64) / 1_000_000
        );
        if status != "ok" {
            break;
        }
        done = step;
    }
    save(out_path, &rows, version)
}

async fn run_c(
    qdrant: &Qdrant,
    node: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    recreate: bool,
    out_path: &str,
    version: &str,
) -> Result<()> {
    println!("--- design C: one index per shared field ---");
    let payload = |product: &Product| payload_c(product, assignment);
    prepare(qdrant, COLLECTION_C, products, recreate, &payload).await?;
    let baseline = read_memory(node).await?;
    let mut rows = vec![ok_row("C", 0, (0, 0), baseline, baseline)];
    let fields = assignment.fields();
    let mut done = 0;
    let mut total_client_micros = 0;
    let mut total_server_micros = 0;
    for step in steps_for_c(fields.len()) {
        wait_until_green(qdrant, COLLECTION_C).await?;
        let start = Instant::now();
        let outcome = create_field_indexes(qdrant, &fields[done..step]).await;
        let step_client_micros = start.elapsed().as_micros() as u64;
        total_client_micros += step_client_micros;
        let mut step_server_micros = None;
        let status = match outcome {
            Ok(server_micros) => {
                step_server_micros = Some(server_micros);
                total_server_micros += server_micros;
                "ok"
            }
            Err(error) if is_timeout(error.as_ref()) => "timeout",
            Err(error) => {
                println!("Qdrant refused an index: {error}");
                "refused"
            }
        };
        wait_until_green(qdrant, COLLECTION_C).await?;
        let memory = read_memory(node).await?;
        rows.push(Row {
            design: "C",
            indexes: step,
            step_client_micros,
            step_server_micros,
            total_client_micros,
            total_server_micros,
            memory,
            baseline,
            status,
        });
        println!(
            "{step} indexes: step {} ms on our clock, {} ms on the server, memory +{} MB",
            ms(step_client_micros),
            step_server_micros.map(ms).unwrap_or("-".to_string()),
            (memory.allocated as i64 - baseline.allocated as i64) / 1_000_000
        );
        if status != "ok" {
            break;
        }
        done = step;
    }
    save(out_path, &rows, version)
}

/// Design C has a fixed number of fields. The steps are the E7 steps below it, then all of them.
fn steps_for_c(field_count: usize) -> Vec<usize> {
    let mut steps: Vec<usize> = E7_STEPS
        .iter()
        .copied()
        .filter(|step| *step < field_count)
        .collect();
    steps.push(field_count);
    steps
}

/// One index for each shared field, one after the other.
/// Returns the time Qdrant says it spent on all of them, in microseconds.
async fn create_field_indexes(qdrant: &Qdrant, fields: &[String]) -> Result<u64> {
    let mut server_micros = 0;
    for field in fields {
        server_micros += qdrant.create_keyword_index(COLLECTION_C, field).await?;
    }
    Ok(server_micros)
}

fn ok_row(
    design: &'static str,
    indexes: usize,
    // The index time of the step as (our clock, server), in microseconds. It is also the total.
    step: (u64, u64),
    memory: Memory,
    baseline: Memory,
) -> Row {
    Row {
        design,
        indexes,
        step_client_micros: step.0,
        step_server_micros: Some(step.1),
        total_client_micros: step.0,
        total_server_micros: step.1,
        memory,
        baseline,
        status: "ok",
    }
}

/// Creates the collection with its category indexes, uploads every product, and waits for green.
/// The attribute indexes come later, one step at a time.
async fn prepare(
    qdrant: &Qdrant,
    name: &str,
    products: &[Product],
    recreate: bool,
    payload: &dyn Fn(&Product) -> Value,
) -> Result<()> {
    if qdrant.collection_exists(name).await? {
        if !recreate {
            return Err(format!("{name} exists. Use --recreate to replace it.").into());
        }
        qdrant.delete_collection(name).await?;
    }
    qdrant.create_collection(name).await?;
    for level in 1..=MAX_LEVEL {
        qdrant
            .create_keyword_index(name, &page_field(level))
            .await?;
    }
    let mut entries = Vec::new();
    for (id, product) in products.iter().enumerate() {
        entries.push((id, product));
    }
    println!("uploading {} products to {name}", products.len());
    upload_points(qdrant, name, &entries, payload).await?;
    wait_until_green(qdrant, name).await
}

/// One index for each attribute name, one after the other.
/// Returns the time Qdrant says it spent on all of them, in microseconds.
async fn create_indexes(qdrant: &Qdrant, names: &[String]) -> Result<u64> {
    let mut server_micros = 0;
    for name in names {
        server_micros += qdrant
            .create_keyword_index(COLLECTION_B, &field_name(name))
            .await?;
    }
    Ok(server_micros)
}

/// Reads the memory a few times and keeps the middle value of each number.
async fn read_memory(node: &Qdrant) -> Result<Memory> {
    let mut allocated = Vec::new();
    let mut resident = Vec::new();
    for read in 0..MEMORY_READS {
        if read > 0 {
            tokio::time::sleep(Duration::from_secs(MEMORY_PAUSE_SECS)).await;
        }
        let (now_allocated, now_resident) = node.memory().await?;
        allocated.push(now_allocated);
        resident.push(now_resident);
    }
    allocated.sort();
    resident.sort();
    Ok(Memory {
        allocated: allocated[MEMORY_READS / 2],
        resident: resident[MEMORY_READS / 2],
    })
}

fn save(path: &str, rows: &[Row], version: &str) -> Result<()> {
    let mut lines = Vec::new();
    for row in rows {
        lines.push(format!(
            "{},{},{},{},{},{},{},{},{},{},{},{version}",
            row.design,
            row.indexes,
            ms(row.step_client_micros),
            row.step_server_micros.map(ms).unwrap_or_default(),
            ms(row.total_client_micros),
            ms(row.total_server_micros),
            row.memory.allocated,
            row.memory.resident,
            row.memory.allocated as i64 - row.baseline.allocated as i64,
            row.memory.resident as i64 - row.baseline.resident as i64,
            row.status,
        ));
    }
    append_lines(path, HEADER, &lines)?;
    Ok(())
}
