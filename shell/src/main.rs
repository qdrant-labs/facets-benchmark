mod bench;
mod csv;
mod data;
mod e4;
mod e5;
mod e6;
mod e7;
mod green;
mod load;
mod qdrant;

use facets_core::plan::{Scenario, all_scenarios, plan_e1, plan_e2, plan_e3};
use facets_core::types::Product;
use qdrant::{Qdrant, Result};
use std::env;

const USAGE: &str = "usage: facets_bench <plan|load|index|e1|e2|e3|e4|e5plan|e5load|e5|e6|e7|e8|drop> [--data FILE] [--recreate] [--repeats N] [--out FILE] [--accuracy FILE] [--seconds N] [--e4-out FILE] [--e7-out FILE] [--steps FILE] [--latency FILE] [--dir FOLDER] [--queries N] [--e5-out FILE] [--e5-summary FILE]
drop: lists the collections. `drop NAME... --yes` or `drop --all --yes` deletes them.
environment: QDRANT_URL (default http://localhost:6333), QDRANT_API_KEY, QDRANT_NODE_URL (E7 only)";

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(command) = args.first() else {
        return Err(USAGE.into());
    };
    let qdrant = Qdrant::new(
        env::var("QDRANT_URL").unwrap_or("http://localhost:6333".to_string()),
        env::var("QDRANT_API_KEY").ok(),
    );
    // This command needs no data, so it runs before the data file is read.
    if command == "drop" {
        return drop_collections(&qdrant, &args).await;
    }
    let data_path = flag_value(&args, "--data").unwrap_or("data/industrial.jsonl".to_string());
    let products = data::read_products(&data_path);

    match command.as_str() {
        "plan" => {
            print_plan("E1", &plan_e1(&products));
            print_plan("E2", &plan_e2(&products));
            print_plan("E3", &plan_e3(&products));
            Ok(())
        }
        "load" => {
            let recreate = args.contains(&"--recreate".to_string());
            load::load(&qdrant, &products, &all_scenarios(&products), recreate).await
        }
        "index" => load::add_missing_indexes(&qdrant, &all_scenarios(&products)).await,
        "e1" => run_experiment(&qdrant, "E1", plan_e1(&products), &args).await,
        "e2" => run_experiment(&qdrant, "E2", plan_e2(&products), &args).await,
        "e3" => run_experiment(&qdrant, "E3", plan_e3(&products), &args).await,
        "e4" => run_e4(&qdrant, &products, &args).await,
        "e5plan" => e5::run_e5_plan(&products, &e5_dir(&args)),
        "e5load" => {
            let recreate = args.contains(&"--recreate".to_string());
            e5::run_e5_load(&qdrant, &products, &e5_dir(&args), recreate).await
        }
        "e5" => run_e5(&qdrant, &products, &args).await,
        "e6" => run_e6(&qdrant, &products, &args).await,
        "e7" => run_e7(&qdrant, &products, &args).await,
        "e8" => run_e8(&qdrant, &products, &args).await,
        _ => Err(USAGE.into()),
    }
}

/// Deletes collections, so that the cluster can be reused. Without `--yes` it only lists.
async fn drop_collections(qdrant: &Qdrant, args: &[String]) -> Result<()> {
    let existing = qdrant.list_collections().await?;
    let all = args.contains(&"--all".to_string());
    let confirmed = args.contains(&"--yes".to_string());
    // Names are the arguments after the command that are not flags.
    let named: Vec<&String> = args
        .iter()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"))
        .collect();

    let mut chosen: Vec<&String> = Vec::new();
    for name in &existing {
        if all || named.contains(&name) {
            chosen.push(name);
        }
    }
    for name in &named {
        if !existing.contains(name) {
            return Err(format!("no collection named {name}").into());
        }
    }

    println!("collections on the cluster: {}", existing.join(", "));
    if chosen.is_empty() {
        println!("nothing chosen. Give names, or --all.");
        return Ok(());
    }
    if !confirmed {
        println!("would delete: {}. Add --yes to do it.", join(&chosen));
        return Ok(());
    }
    for name in chosen {
        qdrant.delete_collection(name).await?;
        println!("deleted {name}");
    }
    Ok(())
}

fn join(names: &[&String]) -> String {
    let texts: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
    texts.join(", ")
}

/// E7 builds its own two collections and adds indexes step by step.
async fn run_e7(qdrant: &Qdrant, products: &[Product], args: &[String]) -> Result<()> {
    // Memory comes from one node's telemetry. QDRANT_NODE_URL points at that node, if the main address is a load balancer.
    let node = Qdrant::new(
        env::var("QDRANT_NODE_URL")
            .or(env::var("QDRANT_URL"))
            .unwrap_or("http://localhost:6333".to_string()),
        env::var("QDRANT_API_KEY").ok(),
    );
    let recreate = args.contains(&"--recreate".to_string());
    let out = flag_value(args, "--e7-out").unwrap_or("results/e7.csv".to_string());
    e7::run_e7(qdrant, &node, products, recreate, &out).await
}

/// E4 sends panels from several shoppers at once, on the E1 collections.
async fn run_e4(qdrant: &Qdrant, products: &[Product], args: &[String]) -> Result<()> {
    let seconds = flag_value(args, "--seconds")
        .unwrap_or("30".to_string())
        .parse()?;
    let out = flag_value(args, "--e4-out").unwrap_or("results/e4.csv".to_string());
    e4::run_e4(qdrant, products, seconds, &out).await
}

fn e5_dir(args: &[String]) -> String {
    flag_value(args, "--dir").unwrap_or("data/e5_industrial".to_string())
}

/// E5 searches the vector collection that `e5load` built. `--queries N` runs only the first N queries.
async fn run_e5(qdrant: &Qdrant, products: &[Product], args: &[String]) -> Result<()> {
    let limit = match flag_value(args, "--queries") {
        Some(text) => Some(text.parse()?),
        None => None,
    };
    let out = flag_value(args, "--e5-out").unwrap_or("results/e5.csv".to_string());
    let summary = flag_value(args, "--e5-summary").unwrap_or("results/e5_summary.csv".to_string());
    e5::run_e5(qdrant, products, &e5_dir(args), limit, &out, &summary).await
}

/// E6 builds its own two collections and adds an attribute to them.
async fn run_e6(qdrant: &Qdrant, products: &[Product], args: &[String]) -> Result<()> {
    let repeats = flag_value(args, "--repeats")
        .unwrap_or("50".to_string())
        .parse()?;
    let recreate = args.contains(&"--recreate".to_string());
    let steps = flag_value(args, "--steps").unwrap_or("results/e6_steps.csv".to_string());
    let latency = flag_value(args, "--latency").unwrap_or("results/e6_latency.csv".to_string());
    e6::run_e6(qdrant, products, repeats, recreate, &steps, &latency).await
}

/// E8 uses the pages of E1, and the pages of E3 that have at least one click.
async fn run_e8(qdrant: &Qdrant, products: &[Product], args: &[String]) -> Result<()> {
    let mut scenarios = plan_e1(products);
    for scenario in plan_e3(products) {
        if !scenario.filters.is_empty() {
            scenarios.push(scenario);
        }
    }
    print_plan("E8", &scenarios);
    let repeats = flag_value(args, "--repeats")
        .unwrap_or("100".to_string())
        .parse()?;
    let out = flag_value(args, "--out").unwrap_or("results/runs.csv".to_string());
    let accuracy = flag_value(args, "--accuracy").unwrap_or("results/accuracy.csv".to_string());
    bench::run_e8(qdrant, &scenarios, repeats, &out, &accuracy).await
}

async fn run_experiment(
    qdrant: &Qdrant,
    name: &str,
    scenarios: Vec<Scenario>,
    args: &[String],
) -> Result<()> {
    print_plan(name, &scenarios);
    let repeats = flag_value(args, "--repeats")
        .unwrap_or("100".to_string())
        .parse()?;
    let out = flag_value(args, "--out").unwrap_or("results/runs.csv".to_string());
    bench::run(qdrant, name, &scenarios, repeats, &out).await
}

/// The value after a flag, for example `--repeats 100`.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let position = args.iter().position(|arg| arg == flag)?;
    args.get(position + 1).cloned()
}

fn print_plan(experiment: &str, scenarios: &[Scenario]) {
    println!("--- {experiment} ---");
    for scenario in scenarios {
        let names: Vec<&str> = scenario.panel.iter().map(|a| a.name.as_str()).collect();
        let mut clicks = Vec::new();
        for filter in &scenario.filters {
            clicks.push(format!("{} = {}", filter.name, filter.value));
        }
        println!(
            "{:<11} {:<36} {:>7} of {:>7} products  panel: {}",
            scenario.label,
            scenario.page.label(),
            scenario.matching,
            scenario.page_size,
            names.join(", ")
        );
        if !clicks.is_empty() {
            println!("{:<11} clicks: {}", "", clicks.join(" | "));
        }
    }
}
