use crate::types::{Page, Product};
use std::collections::HashMap;

pub const PANEL_SIZE: usize = 10;
/// An attribute with more distinct values than this does not belong in a panel.
pub const MAX_PANEL_VALUES: usize = 100;

#[derive(Clone)]
pub struct AttrStats {
    pub name: String,
    /// How many products of the page have this attribute.
    pub covered: usize,
    /// How many products have each value. These are the exact answers.
    pub value_counts: HashMap<String, u64>,
}

pub fn products_in_page<'a>(products: &'a [Product], page: &Page) -> Vec<&'a Product> {
    let mut found = Vec::new();
    for product in products {
        if product.is_in(page) {
            found.push(product);
        }
    }
    found
}

/// Statistics for every attribute name found in the given products.
pub fn attribute_stats(products: &[&Product]) -> Vec<AttrStats> {
    let mut by_name: HashMap<&str, AttrStats> = HashMap::new();
    for product in products {
        for (name, value) in &product.attributes {
            let stats = by_name.entry(name).or_insert_with(|| AttrStats {
                name: name.clone(),
                covered: 0,
                value_counts: HashMap::new(),
            });
            stats.covered += 1;
            *stats.value_counts.entry(value.clone()).or_insert(0) += 1;
        }
    }
    by_name.into_values().collect()
}

/// How many different "name=value" strings the products have. Design A needs this as its limit.
pub fn distinct_pairs(stats: &[AttrStats]) -> usize {
    let mut total = 0;
    for attribute in stats {
        total += attribute.value_counts.len();
    }
    total
}

/// The attributes most products have, skipping those with too many values.
/// Ties are broken by name, so the result is always the same.
pub fn pick_panel(stats: &[AttrStats], size: usize) -> Vec<AttrStats> {
    let mut usable: Vec<AttrStats> = Vec::new();
    for attribute in stats {
        if attribute.value_counts.len() <= MAX_PANEL_VALUES {
            usable.push(attribute.clone());
        }
    }
    usable.sort_by(|a, b| b.covered.cmp(&a.covered).then_with(|| a.name.cmp(&b.name)));
    usable.truncate(size);
    usable
}

/// The same attributes as `panel`, in the same order, with the counts of other products.
/// An attribute that no product has gets empty counts.
pub fn panel_from(stats: &[AttrStats], panel: &[AttrStats]) -> Vec<AttrStats> {
    let mut result = Vec::new();
    for wanted in panel {
        let mut found = AttrStats {
            name: wanted.name.clone(),
            covered: 0,
            value_counts: HashMap::new(),
        };
        for attribute in stats {
            if attribute.name == wanted.name {
                found = attribute.clone();
            }
        }
        result.push(found);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product(attributes: &[(&str, &str)]) -> Product {
        Product {
            asin: String::new(),
            attributes: attributes
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            categories: Vec::new(),
        }
    }

    #[test]
    fn counts_values_and_coverage() {
        let a = product(&[("Color", "red"), ("Brand", "x")]);
        let b = product(&[("Color", "red")]);
        let c = product(&[("Color", "blue")]);
        let stats = attribute_stats(&[&a, &b, &c]);
        let color = stats.iter().find(|s| s.name == "Color").unwrap();
        assert_eq!(color.covered, 3);
        assert_eq!(color.value_counts["red"], 2);
        assert_eq!(distinct_pairs(&stats), 3);
    }

    #[test]
    fn a_smaller_panel_is_the_front_of_a_bigger_one() {
        let mut products = Vec::new();
        for i in 0..30 {
            let names: Vec<String> = (0..=i).map(|n| format!("attr{n:02}")).collect();
            let pairs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x")).collect();
            products.push(product(&pairs));
        }
        let refs: Vec<&Product> = products.iter().collect();
        let stats = attribute_stats(&refs);
        let small = pick_panel(&stats, 5);
        let big = pick_panel(&stats, 10);
        for (a, b) in small.iter().zip(&big) {
            assert_eq!(a.name, b.name);
        }
        assert_eq!(small.len(), 5);
        assert_eq!(big.len(), 10);
    }

    #[test]
    fn panel_from_keeps_order_and_fills_missing_attributes() {
        let a = product(&[("Color", "red"), ("Brand", "x")]);
        let b = product(&[("Color", "red")]);
        let panel = pick_panel(&attribute_stats(&[&a, &b]), 2);
        let only_b = attribute_stats(&[&b]);
        let moved = panel_from(&only_b, &panel);
        assert_eq!(moved[0].name, panel[0].name);
        assert_eq!(moved[1].name, panel[1].name);
        let brand = moved.iter().find(|s| s.name == "Brand").unwrap();
        assert!(brand.value_counts.is_empty());
    }

    #[test]
    fn panel_prefers_coverage_and_skips_many_valued_attributes() {
        let mut products = Vec::new();
        for i in 0..200 {
            products.push(product(&[("Model", &i.to_string()), ("Color", "red")]));
        }
        products.push(product(&[("Color", "blue")]));
        let refs: Vec<&Product> = products.iter().collect();
        let panel = pick_panel(&attribute_stats(&refs), PANEL_SIZE);
        assert_eq!(panel.len(), 1);
        assert_eq!(panel[0].name, "Color");
    }
}
