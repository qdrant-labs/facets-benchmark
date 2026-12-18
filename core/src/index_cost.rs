use crate::types::Product;
use std::collections::HashMap;

/// E7 indexes this many attributes at each step, for example 10, then 25, then 50.
pub const E7_STEPS: [usize; 8] = [10, 25, 50, 100, 150, 250, 500, 1000];

/// Attribute names, the most common first. Ties are sorted by name.
/// "Common" means how many products have the attribute.
pub fn attributes_by_coverage(products: &[Product]) -> Vec<String> {
    let mut covered: HashMap<&str, usize> = HashMap::new();
    for product in products {
        for (name, _) in &product.attributes {
            *covered.entry(name.as_str()).or_insert(0) += 1;
        }
    }
    let mut names: Vec<(&str, usize)> = covered.into_iter().collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    names
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product(names: &[&str]) -> Product {
        Product {
            asin: String::new(),
            attributes: names
                .iter()
                .map(|name| (name.to_string(), "x".to_string()))
                .collect(),
            categories: Vec::new(),
        }
    }

    #[test]
    fn attributes_are_sorted_by_coverage_then_name() {
        let products = vec![
            product(&["b", "a"]),
            product(&["b", "c"]),
            product(&["b", "c", "a"]),
        ];
        assert_eq!(attributes_by_coverage(&products), vec!["b", "a", "c"]);
    }
}
