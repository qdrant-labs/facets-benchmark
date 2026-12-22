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
use facets_core::shared_fields::{Assignment, assign_fields};
use facets_core::types::Product;
use qdrant::{Qdrant, Result};
use std::env;

const USAGE: &str = "usage: facets_bench <plan|lean-graph|load|index|e1|e2|e3|e4|e5plan|e5load|e5|e6|e7|e8|drop> [--data FILE] [--graph-out FILE] [--recreate] [--repeats N] [--out FILE] [--accuracy FILE] [--seconds N] [--e4-out FILE] [--e7-out FILE] [--steps FILE] [--latency FILE] [--dir FOLDER] [--queries N] [--e5-out FILE] [--e5-summary FILE] [--design a|b|c (E7), b|c (E5)]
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
    // Design C needs it for every command that loads or asks.
    let assignment = assign_fields(&products);

    match command.as_str() {
        "plan" => {
            print_plan("E1", &plan_e1(&products));
            print_plan("E2", &plan_e2(&products));
            print_plan("E3", &plan_e3(&products));
            print_fields(&assignment);
            print_page_indexes(&products, &assignment);
            e6::print_shared_field_overwrites(&products, &assignment)?;
            check_fields(&all_scenarios(&products), &assignment)
        }
        "lean-graph" => {
            let out = flag_value(&args, "--graph-out")
                .unwrap_or("proofs/Proofs/RealGraph.lean".to_string());
            write_lean_graph(&products, &out)
        }
        "load" => {
            let recreate = args.contains(&"--recreate".to_string());
            let scenarios = all_scenarios(&products);
            check_fields(&scenarios, &assignment)?;
            load::load(&qdrant, &products, &scenarios, &assignment, recreate).await
        }
        "index" => load::add_missing_indexes(&qdrant, &all_scenarios(&products), &assignment).await,
        "e1" => run_experiment(&qdrant, "E1", plan_e1(&products), &assignment, &args).await,
        "e2" => run_experiment(&qdrant, "E2", plan_e2(&products), &assignment, &args).await,
        "e3" => run_experiment(&qdrant, "E3", plan_e3(&products), &assignment, &args).await,
        "e4" => run_e4(&qdrant, &products, &assignment, &args).await,
        "e5plan" => e5::run_e5_plan(&products, &e5_dir(&args), &assignment),
        "e5load" => {
            let recreate = args.contains(&"--recreate".to_string());
            let which = e5::Which::from_flag(flag_value(&args, "--design"))?;
            let dir = e5_dir(&args);
            e5::run_e5_load(&qdrant, &products, &dir, &assignment, which, recreate).await
        }
        "e5" => run_e5(&qdrant, &products, &assignment, &args).await,
        "e6" => run_e6(&qdrant, &products, &assignment, &args).await,
        "e7" => run_e7(&qdrant, &products, &assignment, &args).await,
        "e8" => run_e8(&qdrant, &products, &assignment, &args).await,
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
async fn run_e7(
    qdrant: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    args: &[String],
) -> Result<()> {
    // Memory comes from one node's telemetry. QDRANT_NODE_URL points at that node, if the main address is a load balancer.
    let node = Qdrant::new(
        env::var("QDRANT_NODE_URL")
            .or(env::var("QDRANT_URL"))
            .unwrap_or("http://localhost:6333".to_string()),
        env::var("QDRANT_API_KEY").ok(),
    );
    let recreate = args.contains(&"--recreate".to_string());
    let out = flag_value(args, "--e7-out").unwrap_or("results/e7.csv".to_string());
    let designs = e7::Designs::from_flag(flag_value(args, "--design"))?;
    e7::run_e7(qdrant, &node, products, assignment, designs, recreate, &out).await
}

/// E4 sends panels from several shoppers at once, on the E1 collections.
async fn run_e4(
    qdrant: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    args: &[String],
) -> Result<()> {
    let seconds = flag_value(args, "--seconds")
        .unwrap_or("30".to_string())
        .parse()?;
    let out = flag_value(args, "--e4-out").unwrap_or("results/e4.csv".to_string());
    e4::run_e4(qdrant, products, assignment, seconds, &out).await
}

fn e5_dir(args: &[String]) -> String {
    flag_value(args, "--dir").unwrap_or("data/e5_industrial".to_string())
}

/// E5 searches the vector collection that `e5load` built. `--queries N` runs only the first N queries.
async fn run_e5(
    qdrant: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    args: &[String],
) -> Result<()> {
    let which = e5::Which::from_flag(flag_value(args, "--design"))?;
    let limit = match flag_value(args, "--queries") {
        Some(text) => Some(text.parse()?),
        None => None,
    };
    let out = flag_value(args, "--e5-out").unwrap_or("results/e5.csv".to_string());
    let summary = flag_value(args, "--e5-summary").unwrap_or("results/e5_summary.csv".to_string());
    let dir = e5_dir(args);
    let files = e5::Outputs {
        rows: &out,
        summary: &summary,
    };
    e5::run_e5(qdrant, products, &dir, assignment, which, limit, &files).await
}

/// E6 builds its own two collections and adds an attribute to them.
async fn run_e6(
    qdrant: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    args: &[String],
) -> Result<()> {
    let repeats = flag_value(args, "--repeats")
        .unwrap_or("50".to_string())
        .parse()?;
    let recreate = args.contains(&"--recreate".to_string());
    let steps = flag_value(args, "--steps").unwrap_or("results/e6_steps.csv".to_string());
    let latency = flag_value(args, "--latency").unwrap_or("results/e6_latency.csv".to_string());
    e6::run_e6(
        qdrant, products, assignment, repeats, recreate, &steps, &latency,
    )
    .await
}

/// E8 uses the pages of E1, and the pages of E3 that have at least one click.
async fn run_e8(
    qdrant: &Qdrant,
    products: &[Product],
    assignment: &Assignment,
    args: &[String],
) -> Result<()> {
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
    bench::run_e8(qdrant, &scenarios, assignment, repeats, &out, &accuracy).await
}

async fn run_experiment(
    qdrant: &Qdrant,
    name: &str,
    scenarios: Vec<Scenario>,
    assignment: &Assignment,
    args: &[String],
) -> Result<()> {
    print_plan(name, &scenarios);
    let repeats = flag_value(args, "--repeats")
        .unwrap_or("100".to_string())
        .parse()?;
    let out = flag_value(args, "--out").unwrap_or("results/runs.csv".to_string());
    bench::run(qdrant, name, &scenarios, assignment, repeats, &out).await
}

/// The value after a flag, for example `--repeats 100`.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let position = args.iter().position(|arg| arg == flag)?;
    args.get(position + 1).cloned()
}

/// Writes the conflict graph of design C as Lean data, for the proofs in `proofs/Proofs`.
/// Each name is a number. `adjacent[a]` lists the names that must not share a field with `a`.
fn write_lean_graph(products: &[Product], out: &str) -> Result<()> {
    let graph = facets_core::shared_fields::conflict_graph(products);
    std::fs::write(out, facets_core::shared_fields::lean_graph_text(&graph))?;
    println!("wrote {out}");
    Ok(())
}

/// How many fields design C needs, and the least any assignment could use.
fn print_fields(assignment: &Assignment) {
    println!("--- design C ---");
    println!(
        "{} attribute names share {} fields. The most names in one category is {}.",
        assignment.name_count(),
        assignment.field_count(),
        assignment.largest_group
    );
}

/// What the E6 and E2 page indexes in each design: how many fields hold a value on this page,
/// and how many indexed values a product has on average.
fn print_page_indexes(products: &[Product], assignment: &Assignment) {
    let Some(scenario) = plan_e2(products)
        .into_iter()
        .find(|scenario| scenario.panel.len() == 10)
    else {
        return;
    };
    let page = facets_core::panel::products_in_page(products, &scenario.page);
    let mut used = std::collections::HashSet::new();
    let mut values_c = 0;
    let mut values_b = 0;
    for product in &page {
        for (name, _) in &product.attributes {
            if assignment.index_of(name).is_some() {
                used.insert(assignment.field(name));
                values_c += 1;
            }
            if scenario
                .panel
                .iter()
                .any(|attribute| attribute.name == *name)
            {
                values_b += 1;
            }
        }
    }
    let size = page.len() as f64;
    println!(
        "page {} ({} products): design C has {} indexes, {} of them with a value on this page, {:.1} indexed values per product",
        scenario.page.label(),
        page.len(),
        assignment.field_count() + 3,
        used.len(),
        values_c as f64 / size
    );
    println!(
        "design B indexes the {} panel attributes: {:.1} indexed values per product",
        scenario.panel.len(),
        values_b as f64 / size
    );
}

/// Design C can only ask for names that have a field.
fn check_fields(scenarios: &[Scenario], assignment: &Assignment) -> Result<()> {
    for scenario in scenarios {
        let mut names: Vec<&str> = scenario.panel.iter().map(|a| a.name.as_str()).collect();
        names.extend(scenario.filters.iter().map(|click| click.name.as_str()));
        for name in names {
            if assignment.index_of(name).is_none() {
                return Err(format!("design C has no field for \"{name}\"").into());
            }
        }
    }
    println!("design C has a field for every panel and click attribute");
    Ok(())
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
