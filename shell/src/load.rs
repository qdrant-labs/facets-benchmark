use crate::green::wait_until_green;
use crate::qdrant::{Qdrant, Result};
use facets_core::naming::{attr_tag, field_name};
use facets_core::plan::{Scenario, indexed_attribute_names};
use facets_core::requests::{ATTRS_FIELD, page_field};
use facets_core::shared_fields::{Assignment, shared_value};
use facets_core::types::{MAX_LEVEL, Product};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// All three collections serve E1, E2 and E3. The "e1" is only the name they were first made with.
pub const COLLECTION_A: &str = "facets_e1_a";
pub const COLLECTION_B: &str = "facets_e1_b";
pub const COLLECTION_C: &str = "facets_e1_c";
pub const BATCH_SIZE: usize = 1_000;
/// Qdrant Cloud allows 100 payload indexes per collection by default.
const MAX_INDEXES: usize = 100;

/// The fields design A indexes: the attribute list and one field for each category level.
pub fn indexes_a() -> Vec<String> {
    let mut fields = vec![ATTRS_FIELD.to_string()];
    for level in 1..=MAX_LEVEL {
        fields.push(page_field(level));
    }
    fields
}

/// The fields design B indexes: every panel attribute of every experiment, and the category levels.
fn indexes_b(scenarios: &[Scenario]) -> Result<Vec<String>> {
    let mut fields: Vec<String> = Vec::new();
    for name in indexed_attribute_names(scenarios) {
        fields.push(field_name(&name));
    }
    for level in 1..=MAX_LEVEL {
        fields.push(page_field(level));
    }
    if fields.len() > MAX_INDEXES {
        return Err(format!("design B needs {} indexes", fields.len()).into());
    }
    Ok(fields)
}

/// The fields design C indexes: every shared field, and the category levels.
/// The set is fixed when the collection is built, so no attribute needs an index of its own.
pub fn indexes_c(assignment: &Assignment) -> Vec<String> {
    let mut fields = assignment.fields();
    for level in 1..=MAX_LEVEL {
        fields.push(page_field(level));
    }
    fields
}

/// Builds the three collections from the products.
pub async fn load(
    qdrant: &Qdrant,
    products: &[Product],
    scenarios: &[Scenario],
    assignment: &Assignment,
    recreate: bool,
) -> Result<()> {
    let b_indexes = indexes_b(scenarios)?;
    let c_indexes = indexes_c(assignment);
    prepare(qdrant, COLLECTION_A, &indexes_a(), recreate).await?;
    prepare(qdrant, COLLECTION_B, &b_indexes, recreate).await?;
    prepare(qdrant, COLLECTION_C, &c_indexes, recreate).await?;
    upload(qdrant, products, assignment).await?;
    wait_until_green(qdrant, COLLECTION_A).await?;
    wait_until_green(qdrant, COLLECTION_B).await?;
    wait_until_green(qdrant, COLLECTION_C).await
}

/// Adds the indexes designs B and C are missing, without reloading any data.
pub async fn add_missing_indexes(
    qdrant: &Qdrant,
    scenarios: &[Scenario],
    assignment: &Assignment,
) -> Result<()> {
    add_missing(qdrant, COLLECTION_B, &indexes_b(scenarios)?).await?;
    add_missing(qdrant, COLLECTION_C, &indexes_c(assignment)).await
}

async fn add_missing(qdrant: &Qdrant, collection: &str, wanted: &[String]) -> Result<()> {
    wait_until_green(qdrant, collection).await?;
    let existing = qdrant.indexed_fields(collection).await?;
    for field in wanted {
        if !existing.contains(field) {
            println!("creating index on {field} in {collection}");
            qdrant.create_keyword_index(collection, field).await?;
        }
    }
    wait_until_green(qdrant, collection).await
}

/// Creates the collection and its indexes. Indexes come first, so uploads fill them directly.
async fn prepare(qdrant: &Qdrant, name: &str, indexes: &[String], recreate: bool) -> Result<()> {
    if qdrant.collection_exists(name).await? {
        if !recreate {
            return Err(format!("{name} exists. Use --recreate to replace it.").into());
        }
        qdrant.delete_collection(name).await?;
    }
    qdrant.create_collection(name).await?;
    for field in indexes {
        qdrant.create_keyword_index(name, field).await?;
    }
    Ok(())
}

async fn upload(qdrant: &Qdrant, products: &[Product], assignment: &Assignment) -> Result<()> {
    for (batch_number, batch) in products.chunks(BATCH_SIZE).enumerate() {
        let first_id = batch_number * BATCH_SIZE;
        qdrant
            .upsert(COLLECTION_A, points(batch, first_id, &payload_a))
            .await?;
        qdrant
            .upsert(COLLECTION_B, points(batch, first_id, &payload_b))
            .await?;
        let payload = |product: &Product| payload_c(product, assignment);
        qdrant
            .upsert(COLLECTION_C, points(batch, first_id, &payload))
            .await?;
        if batch_number % 50 == 0 {
            println!(
                "uploaded {} of {} products",
                first_id + batch.len(),
                products.len()
            );
        }
    }
    Ok(())
}

fn points(batch: &[Product], first_id: usize, payload: &dyn Fn(&Product) -> Value) -> Vec<Value> {
    let mut points = Vec::new();
    for (offset, product) in batch.iter().enumerate() {
        points.push(json!({ "id": first_id + offset, "vector": {}, "payload": payload(product) }));
    }
    points
}

/// The category at each level, as `cat_l1`, `cat_l2`, `cat_l3`.
fn category_payload(product: &Product) -> Map<String, Value> {
    let mut payload = Map::new();
    for level in 1..=MAX_LEVEL {
        if let Some(category) = product.categories.get(level - 1) {
            payload.insert(page_field(level), json!(category));
        }
    }
    payload
}

/// Design A: all attributes in one list of "name=value" strings.
pub fn payload_a(product: &Product) -> Value {
    let mut payload = category_payload(product);
    let mut tags = Vec::new();
    for (name, value) in &product.attributes {
        tags.push(attr_tag(name, value));
    }
    payload.insert(ATTRS_FIELD.to_string(), json!(tags));
    Value::Object(payload)
}

/// Design B: one payload field for each attribute the product has.
pub fn payload_b(product: &Product) -> Value {
    let mut payload = category_payload(product);
    for (name, value) in &product.attributes {
        payload.insert(field_name(name), json!(value));
    }
    Value::Object(payload)
}

/// Design C: each value is stored as "name|value" in the shared field of its name.
/// Only navigational names have a field.
/// A field holds a list, because one name can have several values on a product.
pub fn payload_c(product: &Product, assignment: &Assignment) -> Value {
    let mut payload = category_payload(product);
    let mut by_field: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in &product.attributes {
        // An attribute that no page lists is not facetable, so it is not stored.
        if assignment.index_of(name).is_none() {
            continue;
        }
        by_field
            .entry(assignment.field(name))
            .or_default()
            .push(shared_value(name, value));
    }
    for (field, values) in by_field {
        payload.insert(field, json!(values));
    }
    Value::Object(payload)
}

/// Writes the products with the given ids to one collection. A point that exists is replaced.
/// Returns the time Qdrant says it spent on all batches together, in microseconds.
pub async fn upload_points(
    qdrant: &Qdrant,
    collection: &str,
    entries: &[(usize, &Product)],
    payload: &dyn Fn(&Product) -> Value,
) -> Result<u64> {
    let mut server_micros = 0;
    for batch in entries.chunks(BATCH_SIZE) {
        let mut points = Vec::new();
        for (id, product) in batch {
            points.push(json!({ "id": id, "vector": {}, "payload": payload(product) }));
        }
        server_micros += qdrant.upsert(collection, points).await?;
    }
    Ok(server_micros)
}
