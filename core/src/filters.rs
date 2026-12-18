use crate::panel::AttrStats;
use crate::types::{ActiveFilter, Product};
use std::collections::HashMap;

/// The most common value of an attribute among the products. Ties go to the smaller value.
pub fn most_common_value(products: &[&Product], name: &str) -> Option<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for product in products {
        for (n, v) in &product.attributes {
            if n == name {
                *counts.entry(v.as_str()).or_insert(0) += 1;
            }
        }
    }
    let mut best: Option<(&str, usize)> = None;
    for (value, count) in counts {
        let better = match best {
            None => true,
            Some((best_value, best_count)) => {
                count > best_count || (count == best_count && value < best_value)
            }
        };
        if better {
            best = Some((value, count));
        }
    }
    best.map(|(value, _)| value.to_string())
}

/// The products that have every filter.
pub fn keep_matching<'a>(products: &[&'a Product], filters: &[ActiveFilter]) -> Vec<&'a Product> {
    let mut kept = Vec::new();
    for product in products {
        let mut all = true;
        for filter in filters {
            if !product.has(&filter.name, &filter.value) {
                all = false;
                break;
            }
        }
        if all {
            kept.push(*product);
        }
    }
    kept
}

/// Simulates a shopper who clicks `count` times. Each click takes the next panel attribute
/// and its most common value among the products that are left, so the result is never empty.
pub fn pick_filters(products: &[&Product], panel: &[AttrStats], count: usize) -> Vec<ActiveFilter> {
    let mut filters: Vec<ActiveFilter> = Vec::new();
    let mut left: Vec<&Product> = products.to_vec();
    for attribute in panel {
        if filters.len() == count {
            break;
        }
        if let Some(value) = most_common_value(&left, &attribute.name) {
            let filter = ActiveFilter {
                name: attribute.name.clone(),
                value,
            };
            left = keep_matching(&left, std::slice::from_ref(&filter));
            filters.push(filter);
        }
    }
    filters
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{attribute_stats, pick_panel};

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
    fn most_common_value_breaks_ties_by_value() {
        let a = product(&[("Color", "red")]);
        let b = product(&[("Color", "blue")]);
        let c = product(&[("Color", "red")]);
        assert_eq!(
            most_common_value(&[&a, &b, &c], "Color"),
            Some("red".to_string())
        );
        assert_eq!(
            most_common_value(&[&a, &b], "Color"),
            Some("blue".to_string())
        );
        assert_eq!(most_common_value(&[&a], "Size"), None);
    }

    #[test]
    fn each_click_looks_only_at_the_products_that_are_left() {
        // Over all products the most common Size is "L". Among the red products it is "S".
        let products = [
            product(&[("Color", "red"), ("Size", "S")]),
            product(&[("Color", "red"), ("Size", "S")]),
            product(&[("Color", "red"), ("Size", "S")]),
            product(&[("Color", "red"), ("Size", "L")]),
            product(&[("Color", "blue"), ("Size", "L")]),
            product(&[("Color", "blue"), ("Size", "L")]),
            product(&[("Color", "blue"), ("Size", "L")]),
        ];
        let refs: Vec<&Product> = products.iter().collect();
        let panel = pick_panel(&attribute_stats(&refs), 2);
        let filters = pick_filters(&refs, &panel, 2);
        assert_eq!(filters[0].value, "red");
        assert_eq!(filters[1].value, "S");
        assert_eq!(keep_matching(&refs, &filters).len(), 3);
    }

    #[test]
    fn zero_clicks_keep_every_product() {
        let a = product(&[("Color", "red")]);
        let refs = vec![&a];
        let panel = pick_panel(&attribute_stats(&refs), 1);
        let filters = pick_filters(&refs, &panel, 0);
        assert!(filters.is_empty());
        assert_eq!(keep_matching(&refs, &filters).len(), 1);
    }
}
