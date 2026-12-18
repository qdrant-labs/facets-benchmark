use facets_core::types::Product;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};

/// Reads one product per line: {"asin": ..., "details": {...}, "categories": [...]}.
pub fn read_products(path: &str) -> Vec<Product> {
    let file = File::open(path).unwrap_or_else(|e| panic!("cannot open {path}: {e}"));
    let mut products = Vec::new();
    for line in BufReader::new(file).lines() {
        let row: Value = serde_json::from_str(&line.unwrap()).unwrap();
        products.push(to_product(&row));
    }
    products
}

fn to_product(row: &Value) -> Product {
    let mut attributes = Vec::new();
    for (name, value) in row["details"].as_object().unwrap() {
        attributes.push((name.clone(), value_to_text(value)));
    }
    let mut categories = Vec::new();
    for category in row["categories"].as_array().unwrap() {
        categories.push(category.as_str().unwrap().to_string());
    }
    Product {
        asin: row["asin"].as_str().unwrap().to_string(),
        attributes,
        categories,
    }
}

/// Most values are strings. Anything else is kept as its JSON text.
fn value_to_text(value: &Value) -> String {
    match value.as_str() {
        Some(text) => text.to_string(),
        None => value.to_string(),
    }
}
