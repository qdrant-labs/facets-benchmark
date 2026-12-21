//! E5: for a search page, is it better to count fetched results in code, or to ask for facets?
use crate::bench::{ROUND_TIMEOUT_SECS, send_all, slowest_server_micros};
use crate::csv::{append_lines, ms, quote};
use crate::green::wait_until_green;
use crate::load::{payload_b, payload_c};
use crate::qdrant::{Qdrant, Result, is_timeout};
use facets_core::naming::field_name;
use facets_core::panel::{
    AttrStats, PANEL_SIZE, attribute_stats, distinct_pairs, panel_from, pick_panel,
    products_in_page,
};
use facets_core::plan::Scenario;
use facets_core::requests::{page_field, requests_b, requests_c};
use facets_core::search_panel::{
    E5_CATEGORY_LEVEL, E5_RESULT_COUNTS, TOP_FOR_CATEGORY, count_results, most_common_category,
    share_gap, stats_from_facets, top3_match,
};
use facets_core::shared_fields::{Assignment, values_of_attribute};
use facets_core::stats::{mean, percentile_of_scores, summarize};
use facets_core::types::{Page, Product};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::Instant;

pub const COLLECTION: &str = "facets_e5";
/// The same documents with design C: attribute values in shared fields.
pub const COLLECTION_C: &str = "facets_e5_c";
/// Queries run through every way once before measuring, to warm the cluster up.
const WARMUP_QUERIES: usize = 20;
const UPSERT_BATCH: usize = 250;
const SAVE_EVERY: usize = 100;

const HEADER: &str = "query,asin,way,results_fetched,query_category,picked_category,panel_size,client_latency_ms,server_latency_ms,share_gap_points,top3_match,status,qdrant_version";
const SUMMARY_HEADER: &str = "way,queries,timeouts,client_p50_ms,client_p95_ms,server_p50_ms,server_p95_ms,share_gap_mean,share_gap_p50,share_gap_p95,top3_mean,top3_p50,top3_p5,qdrant_version";

/// One query: the title of a held-out product, as a vector.
struct Query {
    /// Its place in `queries.jsonl`. The true nearest list has the same place.
    number: usize,
    asin: String,
    vector: Vec<f32>,
    /// The browse page of the query's own product.
    page: Page,
}

/// Everything the prepare scripts wrote.
struct Input<'a> {
    dimensions: usize,
    neighbours: usize,
    /// The product of each document. The position is the point id.
    docs: Vec<&'a Product>,
    queries: Vec<Query>,
    /// The nearest document ids of every query, nearest first, one block per query.
    truth: Vec<u32>,
}

/// The ways to build the panel of a search page.
#[derive(Clone, Copy)]
enum Way {
    /// Search for this many results, then count their attributes in code.
    CountResults(usize),
    /// Facets on the category of the query's own product.
    OwnCategory(Layout),
    /// Search for the top results, take their most common category, then facets on it.
    SearchThenFacets(Layout),
}

/// How the attributes are stored: one field each (design B) or shared fields (design C).
#[derive(Clone, Copy)]
enum Layout {
    B,
    C,
}

impl Layout {
    fn collection(&self) -> &'static str {
        match self {
            Layout::B => COLLECTION,
            Layout::C => COLLECTION_C,
        }
    }
}

/// Which designs a run or a load covers.
#[derive(Clone, Copy)]
pub struct Which {
    pub b: bool,
    pub c: bool,
}

impl Which {
    /// `--design b`, `--design c`, or both when the flag is missing.
    pub fn from_flag(flag: Option<String>) -> Result<Which> {
        match flag.as_deref() {
            None => Ok(Which { b: true, c: true }),
            Some("b") | Some("B") => Ok(Which { b: true, c: false }),
            Some("c") | Some("C") => Ok(Which { b: false, c: true }),
            Some(other) => Err(format!("--design is b or c, not {other}").into()),
        }
    }
}

impl Way {
    fn label(&self) -> String {
        match self {
            Way::CountResults(k) => format!("count-{k}"),
            Way::OwnCategory(Layout::B) => "own-category".to_string(),
            Way::OwnCategory(Layout::C) => "own-category-c".to_string(),
            Way::SearchThenFacets(Layout::B) => "search-then-facets".to_string(),
            Way::SearchThenFacets(Layout::C) => "search-then-facets-c".to_string(),
        }
    }

    fn results_fetched(&self) -> String {
        match self {
            Way::CountResults(k) => k.to_string(),
            _ => String::new(),
        }
    }
}

fn all_ways(which: Which) -> Vec<Way> {
    let mut ways = Vec::new();
    if which.b {
        for k in E5_RESULT_COUNTS {
            ways.push(Way::CountResults(k));
        }
        ways.push(Way::OwnCategory(Layout::B));
        ways.push(Way::SearchThenFacets(Layout::B));
    }
    if which.c {
        ways.push(Way::OwnCategory(Layout::C));
        ways.push(Way::SearchThenFacets(Layout::C));
    }
    ways
}

/// What one way gave for one query.
struct Outcome {
    client_micros: u64,
    server_micros: u64,
    counts: Vec<AttrStats>,
    /// The category that way 3 chose.
    picked_category: String,
}

/// What we know about each category: the statistics of all its products.
struct Categories<'a> {
    products: &'a [Product],
    stats: HashMap<String, Vec<AttrStats>>,
}

impl<'a> Categories<'a> {
    fn new(products: &'a [Product]) -> Categories<'a> {
        Categories {
            products,
            stats: HashMap::new(),
        }
    }

    /// The first call for a category reads all products. Later calls are free.
    fn stats_of(&mut self, page: &Page) -> &[AttrStats] {
        let products = self.products;
        self.stats
            .entry(page.value.clone())
            .or_insert_with(|| attribute_stats(&products_in_page(products, page)))
    }
}

/// A row of the results that we need again for the summary.
struct Finished {
    way: usize,
    client_micros: u64,
    server_micros: u64,
    share_gap: f64,
    top3: f64,
}

// ---------------------------------------------------------------- reading the files

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()).into())
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let mut values = Vec::new();
    for chunk in bytes.as_chunks::<4>().0 {
        values.push(f32::from_le_bytes(*chunk));
    }
    values
}

fn numbers(bytes: &[u8]) -> Vec<u32> {
    let mut values = Vec::new();
    for chunk in bytes.as_chunks::<4>().0 {
        values.push(u32::from_le_bytes(*chunk));
    }
    values
}

/// The asin of each line of a jsonl file.
fn read_asins(path: &Path) -> Result<Vec<String>> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut asins = Vec::new();
    for line in text.lines() {
        let row: Value = serde_json::from_str(line)?;
        asins.push(
            row["asin"]
                .as_str()
                .ok_or("a line has no asin")?
                .to_string(),
        );
    }
    Ok(asins)
}

fn product_of<'a>(by_asin: &HashMap<&str, &'a Product>, asin: &str) -> Result<&'a Product> {
    match by_asin.get(asin) {
        Some(product) => Ok(product),
        None => Err(format!("product {asin} is not in the data file").into()),
    }
}

/// Reads the files of the prepare scripts. `limit` keeps only the first queries.
fn read_input<'a>(dir: &Path, products: &'a [Product], limit: Option<usize>) -> Result<Input<'a>> {
    let meta: Value = serde_json::from_slice(&read_bytes(&dir.join("meta.json"))?)?;
    let dimensions = meta["dimensions"]
        .as_u64()
        .ok_or("meta.json has no dimensions")? as usize;
    let neighbours = meta["neighbours"]
        .as_u64()
        .ok_or("meta.json has no neighbours")? as usize;

    let mut by_asin: HashMap<&str, &Product> = HashMap::new();
    for product in products {
        by_asin.insert(product.asin.as_str(), product);
    }

    let mut docs = Vec::new();
    for asin in read_asins(&dir.join("docs.jsonl"))? {
        docs.push(product_of(&by_asin, &asin)?);
    }

    let query_asins = read_asins(&dir.join("queries.jsonl"))?;
    let vectors = floats(&read_bytes(&dir.join("queries.f32"))?);
    let truth = numbers(&read_bytes(&dir.join("truth.u32"))?);
    if vectors.len() != query_asins.len() * dimensions
        || truth.len() != query_asins.len() * neighbours
    {
        return Err("the files in the e5 folder do not agree on the number of queries".into());
    }

    let mut queries = Vec::new();
    for (number, asin) in query_asins.into_iter().enumerate() {
        let product = product_of(&by_asin, &asin)?;
        // A product without a category at this level has no browse page, so it is not a query.
        let Some(category) = product.categories.get(E5_CATEGORY_LEVEL - 1) else {
            continue;
        };
        queries.push(Query {
            number,
            asin,
            vector: vectors[number * dimensions..(number + 1) * dimensions].to_vec(),
            page: Page {
                level: E5_CATEGORY_LEVEL,
                value: category.clone(),
            },
        });
    }
    if let Some(limit) = limit {
        queries.truncate(limit);
    }
    Ok(Input {
        dimensions,
        neighbours,
        docs,
        queries,
        truth,
    })
}

// ---------------------------------------------------------------- the panels

/// The panel of each query: the most common attributes of the category of its own product.
fn plan_panels(input: &Input, categories: &mut Categories) -> Vec<Vec<AttrStats>> {
    let mut panels = Vec::new();
    for query in &input.queries {
        panels.push(pick_panel(categories.stats_of(&query.page), PANEL_SIZE));
    }
    panels
}

/// The shared fields of design C and the category field.
fn index_fields_c(assignment: &Assignment) -> Vec<String> {
    let mut fields = assignment.fields();
    fields.push(page_field(E5_CATEGORY_LEVEL));
    fields
}

/// Design C has a field only for the names that a page lists. Every panel name needs one.
fn check_panels_have_fields(panels: &[Vec<AttrStats>], assignment: &Assignment) -> Result<()> {
    for panel in panels {
        for attribute in panel {
            if assignment.index_of(&attribute.name).is_none() {
                return Err(format!("design C has no field for \"{}\"", attribute.name).into());
            }
        }
    }
    Ok(())
}

/// Every payload field that a facet request of any panel needs, and the category field.
fn index_fields(panels: &[Vec<AttrStats>]) -> Vec<String> {
    let mut fields: Vec<String> = Vec::new();
    for panel in panels {
        for attribute in panel {
            let field = field_name(&attribute.name);
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
    }
    fields.sort();
    fields.push(page_field(E5_CATEGORY_LEVEL));
    fields
}

// ---------------------------------------------------------------- loading

/// Shows what E5 would do, without touching Qdrant: the queries, the panels and the indexes.
pub fn run_e5_plan(products: &[Product], dir: &str, assignment: &Assignment) -> Result<()> {
    let input = read_input(Path::new(dir), products, None)?;
    let mut categories = Categories::new(products);
    let panels = plan_panels(&input, &mut categories);
    let fields = index_fields(&panels);
    check_panels_have_fields(&panels, assignment)?;
    println!(
        "design C: every panel attribute has a field, {} indexes needed",
        index_fields_c(assignment).len()
    );
    println!(
        "{} documents, {} queries with a level-{} category, {} indexes needed",
        input.docs.len(),
        input.queries.len(),
        E5_CATEGORY_LEVEL,
        fields.len()
    );
    for (query, panel) in input.queries.iter().zip(&panels).take(3) {
        let names: Vec<&str> = panel.iter().map(|a| a.name.as_str()).collect();
        println!(
            "query {} in {}: {}",
            query.number,
            query.page.value,
            names.join(", ")
        );
    }
    let mut sizes: Vec<usize> = panels.iter().map(|panel| panel.len()).collect();
    sizes.sort();
    println!(
        "panel sizes: smallest {}, largest {}",
        sizes[0],
        sizes[sizes.len() - 1]
    );
    Ok(())
}

/// Builds the E5 collection: all documents with their vectors and attributes.
pub async fn run_e5_load(
    qdrant: &Qdrant,
    products: &[Product],
    dir: &str,
    assignment: &Assignment,
    which: Which,
    recreate: bool,
) -> Result<()> {
    let dir = Path::new(dir);
    let input = read_input(dir, products, None)?;
    let mut categories = Categories::new(products);
    let panels = plan_panels(&input, &mut categories);
    if which.c {
        check_panels_have_fields(&panels, assignment)?;
    }
    if which.b {
        let fields = index_fields(&panels);
        println!(
            "{} documents, {} queries, {} indexes, vectors of {} numbers",
            input.docs.len(),
            input.queries.len(),
            fields.len(),
            input.dimensions
        );
        build(
            qdrant, COLLECTION, &fields, dir, &input, &payload_b, recreate,
        )
        .await?;
    }
    if which.c {
        let fields = index_fields_c(assignment);
        println!("design C: {} indexes", fields.len());
        let payload = |product: &Product| payload_c(product, assignment);
        build(
            qdrant,
            COLLECTION_C,
            &fields,
            dir,
            &input,
            &payload,
            recreate,
        )
        .await?;
    }
    Ok(())
}

/// Creates one E5 collection with its indexes, uploads the documents, and waits for green.
async fn build(
    qdrant: &Qdrant,
    collection: &str,
    fields: &[String],
    dir: &Path,
    input: &Input<'_>,
    payload: &dyn Fn(&Product) -> Value,
    recreate: bool,
) -> Result<()> {
    if qdrant.collection_exists(collection).await? {
        if !recreate {
            return Err(format!("{collection} exists. Use --recreate to replace it.").into());
        }
        qdrant.delete_collection(collection).await?;
    }
    qdrant
        .create_vector_collection(collection, input.dimensions)
        .await?;
    for field in fields {
        qdrant.create_keyword_index(collection, field).await?;
    }
    upload(qdrant, collection, dir, input, payload).await?;
    wait_until_green(qdrant, collection).await
}

/// Reads the vectors from their file batch by batch, so that they never all sit in memory.
async fn upload(
    qdrant: &Qdrant,
    collection: &str,
    dir: &Path,
    input: &Input<'_>,
    payload: &dyn Fn(&Product) -> Value,
) -> Result<()> {
    let mut file = File::open(dir.join("docs.f32"))?;
    let row_bytes = input.dimensions * 4;
    for (batch_number, batch) in input.docs.chunks(UPSERT_BATCH).enumerate() {
        let first_id = batch_number * UPSERT_BATCH;
        let mut bytes = vec![0u8; batch.len() * row_bytes];
        file.read_exact(&mut bytes)?;
        let mut points = Vec::new();
        for (offset, product) in batch.iter().enumerate() {
            let vector = floats(&bytes[offset * row_bytes..(offset + 1) * row_bytes]);
            points.push(json!({
                "id": first_id + offset,
                "vector": vector,
                "payload": payload(product),
            }));
        }
        qdrant.upsert(collection, points).await?;
        if batch_number % 100 == 0 {
            println!(
                "uploaded {} of {} documents",
                first_id + batch.len(),
                input.docs.len()
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the ways

/// The nearest products have no attributes in the response, only the panel fields.
/// This turns each payload back into a product that the counting code understands.
fn products_from_payloads(payloads: &[Value], panel: &[AttrStats]) -> Vec<Product> {
    let mut products = Vec::new();
    for payload in payloads {
        let mut attributes = Vec::new();
        for attribute in panel {
            if let Some(value) = payload[field_name(&attribute.name)].as_str() {
                attributes.push((attribute.name.clone(), value.to_string()));
            }
        }
        products.push(Product {
            asin: String::new(),
            attributes,
            categories: Vec::new(),
        });
    }
    products
}

fn micros(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

/// Way 1. The clock includes the counting, because the application has to do it.
async fn count_results_way(
    qdrant: &Qdrant,
    query: &Query,
    panel: &[AttrStats],
    results: usize,
) -> Result<Outcome> {
    let fields: Vec<String> = panel.iter().map(|a| field_name(&a.name)).collect();
    let start = Instant::now();
    let answer = qdrant
        .search(
            COLLECTION,
            &query.vector,
            results,
            &fields,
            ROUND_TIMEOUT_SECS,
        )
        .await?;
    let found = products_from_payloads(&answer.payloads, panel);
    let refs: Vec<&Product> = found.iter().collect();
    let counts = count_results(&refs, panel);
    Ok(Outcome {
        client_micros: micros(start),
        server_micros: answer.server_micros,
        counts,
        picked_category: String::new(),
    })
}

/// The facet requests of design B for one category, sent at the same time.
/// Returns the counts and the time of the slowest request on the server.
async fn facets_of(
    qdrant: &Qdrant,
    categories: &mut Categories<'_>,
    assignment: &Assignment,
    layout: Layout,
    page: &Page,
    panel: &[AttrStats],
) -> Result<(Vec<AttrStats>, u64, u64)> {
    // Each request asks for as many values as the category has, so that none is cut off.
    let sized_panel = panel_from(categories.stats_of(page), panel);
    // A shared field also holds the values of other names, so design C asks for every pair.
    let pairs = distinct_pairs(categories.stats_of(page));
    let scenario = Scenario {
        label: "e5".to_string(),
        page: page.clone(),
        page_size: 0,
        filters: Vec::new(),
        matching: 0,
        panel: sized_panel.clone(),
        distinct_pairs: pairs,
    };
    let requests = match layout {
        Layout::B => requests_b(&scenario, false),
        Layout::C => requests_c(&scenario, assignment, false),
    };

    let start = Instant::now();
    let answers = send_all(qdrant, layout.collection(), &requests, ROUND_TIMEOUT_SECS).await?;
    let client = micros(start);
    let server = slowest_server_micros(&answers);
    let mut lists = Vec::new();
    for (attribute, answer) in sized_panel.iter().zip(answers) {
        lists.push(match layout {
            Layout::B => answer.counts,
            Layout::C => values_of_attribute(answer.counts, &attribute.name),
        });
    }
    Ok((stats_from_facets(&sized_panel, lists), client, server))
}

/// Way 2. The category comes from the query's own product, which a real search page would not have.
async fn own_category_way(
    qdrant: &Qdrant,
    categories: &mut Categories<'_>,
    assignment: &Assignment,
    layout: Layout,
    query: &Query,
    panel: &[AttrStats],
) -> Result<Outcome> {
    let (counts, client_micros, server_micros) =
        facets_of(qdrant, categories, assignment, layout, &query.page, panel).await?;
    Ok(Outcome {
        client_micros,
        server_micros,
        counts,
        picked_category: String::new(),
    })
}

/// Way 3. A search finds the category, then facets count it. Returns None when no result has a category.
async fn search_then_facets_way(
    qdrant: &Qdrant,
    categories: &mut Categories<'_>,
    assignment: &Assignment,
    layout: Layout,
    query: &Query,
    panel: &[AttrStats],
) -> Result<Option<Outcome>> {
    let category_field = page_field(E5_CATEGORY_LEVEL);
    let start = Instant::now();
    let answer = qdrant
        .search(
            layout.collection(),
            &query.vector,
            TOP_FOR_CATEGORY,
            std::slice::from_ref(&category_field),
            ROUND_TIMEOUT_SECS,
        )
        .await?;
    let search_micros = micros(start);

    let mut seen = Vec::new();
    for payload in &answer.payloads {
        if let Some(category) = payload[&category_field].as_str() {
            seen.push(category.to_string());
        }
    }
    let Some(picked) = most_common_category(&seen) else {
        return Ok(None);
    };
    let page = Page {
        level: E5_CATEGORY_LEVEL,
        value: picked.clone(),
    };
    let (counts, facet_client, facet_server) =
        facets_of(qdrant, categories, assignment, layout, &page, panel).await?;
    Ok(Some(Outcome {
        client_micros: search_micros + facet_client,
        server_micros: answer.server_micros + facet_server,
        counts,
        picked_category: picked,
    }))
}

async fn measure(
    qdrant: &Qdrant,
    categories: &mut Categories<'_>,
    assignment: &Assignment,
    way: Way,
    query: &Query,
    panel: &[AttrStats],
) -> Result<Option<Outcome>> {
    match way {
        Way::CountResults(k) => Ok(Some(count_results_way(qdrant, query, panel, k).await?)),
        Way::OwnCategory(layout) => Ok(Some(
            own_category_way(qdrant, categories, assignment, layout, query, panel).await?,
        )),
        Way::SearchThenFacets(layout) => {
            search_then_facets_way(qdrant, categories, assignment, layout, query, panel).await
        }
    }
}

// ---------------------------------------------------------------- running

/// The counts over the true nearest products of one query.
fn true_counts(input: &Input, query: &Query, panel: &[AttrStats]) -> Vec<AttrStats> {
    let start = query.number * input.neighbours;
    let mut nearest: Vec<&Product> = Vec::new();
    for id in &input.truth[start..start + input.neighbours] {
        nearest.push(input.docs[*id as usize]);
    }
    count_results(&nearest, panel)
}

fn row(query: &Query, way: Way, panel_size: usize, version: &str, cells: &Cells) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{}",
        query.number,
        query.asin,
        way.label(),
        way.results_fetched(),
        quote(&query.page.value),
        quote(&cells.picked_category),
        panel_size,
        cells.client,
        cells.server,
        cells.share_gap,
        cells.top3,
        cells.status,
        version
    )
}

/// The text of the measured columns of one row.
struct Cells {
    picked_category: String,
    client: String,
    server: String,
    share_gap: String,
    top3: String,
    status: &'static str,
}

impl Cells {
    /// A row without numbers, for a way that did not finish.
    fn empty(status: &'static str) -> Cells {
        Cells {
            picked_category: String::new(),
            client: String::new(),
            server: String::new(),
            share_gap: String::new(),
            top3: String::new(),
            status,
        }
    }
}

/// Where the rows and the summary of a run go.
pub struct Outputs<'a> {
    pub rows: &'a str,
    pub summary: &'a str,
}

/// Runs every way for every query, once each. A way that times out stops, the others go on.
pub async fn run_e5(
    qdrant: &Qdrant,
    products: &[Product],
    dir: &str,
    assignment: &Assignment,
    which: Which,
    limit: Option<usize>,
    files: &Outputs<'_>,
) -> Result<()> {
    let out = files.rows;
    let summary_out = files.summary;
    let input = read_input(Path::new(dir), products, limit)?;
    let mut categories = Categories::new(products);
    let panels = plan_panels(&input, &mut categories);
    if which.c {
        check_panels_have_fields(&panels, assignment)?;
    }
    let ways = all_ways(which);
    let version = qdrant.version().await?;
    println!("{} queries, {} ways", input.queries.len(), ways.len());

    if which.b {
        wait_until_green(qdrant, COLLECTION).await?;
    }
    if which.c {
        wait_until_green(qdrant, COLLECTION_C).await?;
    }
    let warmup = WARMUP_QUERIES.min(input.queries.len());
    println!("warming up with {warmup} queries");
    for (query, panel) in input.queries.iter().zip(&panels).take(warmup) {
        for way in &ways {
            measure(qdrant, &mut categories, assignment, *way, query, panel).await?;
        }
    }

    let mut stopped = vec![false; ways.len()];
    let mut timeouts = vec![0usize; ways.len()];
    let mut finished: Vec<Finished> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for (position, (query, panel)) in input.queries.iter().zip(&panels).enumerate() {
        let truth = true_counts(&input, query, panel);
        for (index, way) in ways.iter().enumerate() {
            if stopped[index] {
                continue;
            }
            match measure(qdrant, &mut categories, assignment, *way, query, panel).await {
                Ok(Some(outcome)) => {
                    let gap = share_gap(&truth, &outcome.counts);
                    let top3 = top3_match(&truth, &outcome.counts);
                    let cells = Cells {
                        picked_category: outcome.picked_category.clone(),
                        client: ms(outcome.client_micros),
                        server: ms(outcome.server_micros),
                        share_gap: format!("{gap:.3}"),
                        top3: format!("{top3:.4}"),
                        status: "ok",
                    };
                    lines.push(row(query, *way, panel.len(), &version, &cells));
                    finished.push(Finished {
                        way: index,
                        client_micros: outcome.client_micros,
                        server_micros: outcome.server_micros,
                        share_gap: gap,
                        top3,
                    });
                }
                Ok(None) => {
                    let cells = Cells::empty("no_category");
                    lines.push(row(query, *way, panel.len(), &version, &cells));
                }
                Err(error) if is_timeout(error.as_ref()) => {
                    println!(
                        "{} timed out on query {}: it stops here",
                        way.label(),
                        query.number
                    );
                    stopped[index] = true;
                    timeouts[index] += 1;
                    let cells = Cells::empty("timeout");
                    lines.push(row(query, *way, panel.len(), &version, &cells));
                }
                Err(error) => {
                    append_lines(out, HEADER, &lines)?;
                    return Err(error);
                }
            }
        }
        if (position + 1) % SAVE_EVERY == 0 {
            append_lines(out, HEADER, &lines)?;
            lines.clear();
            println!("{} of {} queries done", position + 1, input.queries.len());
        }
    }
    append_lines(out, HEADER, &lines)?;
    save_summary(&ways, &finished, &timeouts, &version, summary_out)
}

// ---------------------------------------------------------------- the summary

fn score(value: Option<f64>, decimals: usize) -> String {
    match value {
        Some(value) => format!("{value:.decimals$}"),
        None => String::new(),
    }
}

fn save_summary(
    ways: &[Way],
    finished: &[Finished],
    timeouts: &[usize],
    version: &str,
    path: &str,
) -> Result<()> {
    println!();
    println!(
        "{:<20} {:>8} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "way", "queries", "client p50", "client p95", "gap mean", "gap p50", "gap p95", "top3 mean"
    );
    let mut lines = Vec::new();
    for (index, way) in ways.iter().enumerate() {
        let mine: Vec<&Finished> = finished.iter().filter(|f| f.way == index).collect();
        let client: Vec<u64> = mine.iter().map(|f| f.client_micros).collect();
        let server: Vec<u64> = mine.iter().map(|f| f.server_micros).collect();
        let gaps: Vec<f64> = mine.iter().map(|f| f.share_gap).collect();
        let top3: Vec<f64> = mine.iter().map(|f| f.top3).collect();
        let (Some(client), Some(server)) = (summarize(&client), summarize(&server)) else {
            println!("{:<20} no finished queries", way.label());
            continue;
        };
        println!(
            "{:<20} {:>8} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}",
            way.label(),
            mine.len(),
            ms(client.p50),
            ms(client.p95),
            score(mean(&gaps), 2),
            score(percentile_of_scores(&gaps, 50), 2),
            score(percentile_of_scores(&gaps, 95), 2),
            score(mean(&top3), 3),
        );
        lines.push(format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            way.label(),
            mine.len(),
            timeouts[index],
            ms(client.p50),
            ms(client.p95),
            ms(server.p50),
            ms(server.p95),
            score(mean(&gaps), 3),
            score(percentile_of_scores(&gaps, 50), 3),
            score(percentile_of_scores(&gaps, 95), 3),
            score(mean(&top3), 4),
            score(percentile_of_scores(&top3, 50), 4),
            score(percentile_of_scores(&top3, 5), 4),
            version
        ));
    }
    append_lines(path, SUMMARY_HEADER, &lines)?;
    println!("(share gap in percentage points, times in ms)");
    Ok(())
}
