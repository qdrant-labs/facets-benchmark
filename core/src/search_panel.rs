use crate::compare::Count;
use crate::panel::AttrStats;
use crate::types::Product;
use std::collections::{HashMap, HashSet};

/// E5 fetches this many results of a search, to pick the category of the search page.
pub const TOP_FOR_CATEGORY: usize = 10;
/// E5 compares these numbers of fetched results.
pub const E5_RESULT_COUNTS: [usize; 3] = [100, 500, 1000];
/// Facets of the search page use this level of the category tree.
pub const E5_CATEGORY_LEVEL: usize = 2;

/// Counts the values of the panel attributes in a list of products. Same order as the panel.
/// Other attributes are ignored. This is what the application does with fetched search results.
pub fn count_results(results: &[&Product], panel: &[AttrStats]) -> Vec<AttrStats> {
    let mut counted: Vec<AttrStats> = Vec::new();
    for wanted in panel {
        counted.push(AttrStats {
            name: wanted.name.clone(),
            covered: 0,
            value_counts: HashMap::new(),
        });
    }
    for product in results {
        for (name, value) in &product.attributes {
            for attribute in counted.iter_mut() {
                if attribute.name == *name {
                    attribute.covered += 1;
                    add_one(&mut attribute.value_counts, value);
                }
            }
        }
    }
    counted
}

fn add_one(counts: &mut HashMap<String, u64>, value: &str) {
    match counts.get_mut(value) {
        Some(count) => *count += 1,
        None => {
            counts.insert(value.to_string(), 1);
        }
    }
}

/// Turns facet answers, one list for each panel attribute and in the same order, into counts.
pub fn stats_from_facets(panel: &[AttrStats], answers: Vec<Vec<Count>>) -> Vec<AttrStats> {
    let mut stats = Vec::new();
    for (wanted, counts) in panel.iter().zip(answers) {
        let mut found = AttrStats {
            name: wanted.name.clone(),
            covered: 0,
            value_counts: HashMap::new(),
        };
        for count in counts {
            found.covered += count.count as usize;
            found.value_counts.insert(count.tag, count.count);
        }
        stats.push(found);
    }
    stats
}

/// The category that most results share. When two tie, the one seen first wins.
pub fn most_common_category(categories: &[String]) -> Option<String> {
    let mut best: Option<(&String, usize)> = None;
    for category in categories {
        let times = categories.iter().filter(|other| *other == category).count();
        let better = match best {
            Some((_, best_times)) => times > best_times,
            None => true,
        };
        if better {
            best = Some((category, times));
        }
    }
    best.map(|(category, _)| category.clone())
}

/// Share of each value in percent, among the products that have the attribute.
fn shares(attribute: &AttrStats) -> HashMap<&str, f64> {
    let total: u64 = attribute.value_counts.values().sum();
    let mut result = HashMap::new();
    for (value, count) in &attribute.value_counts {
        result.insert(value.as_str(), *count as f64 * 100.0 / total as f64);
    }
    result
}

/// The attribute with this name, if the list has it.
fn find<'a>(stats: &'a [AttrStats], name: &str) -> Option<&'a AttrStats> {
    stats.iter().find(|attribute| attribute.name == name)
}

/// The attributes of the true panel that have at least one value.
fn attributes_with_values(truth: &[AttrStats]) -> Vec<&AttrStats> {
    truth
        .iter()
        .filter(|attribute| !attribute.value_counts.is_empty())
        .collect()
}

/// How far the shares are from the true shares, in percentage points.
/// Each attribute scores the average gap over all its values. The result is the average over attributes.
pub fn share_gap(truth: &[AttrStats], got: &[AttrStats]) -> f64 {
    let attributes = attributes_with_values(truth);
    if attributes.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0;
    for attribute in &attributes {
        let true_shares = shares(attribute);
        let got_shares = match find(got, &attribute.name) {
            Some(found) if !found.value_counts.is_empty() => shares(found),
            _ => HashMap::new(),
        };
        let mut values: HashSet<&str> = true_shares.keys().copied().collect();
        values.extend(got_shares.keys().copied());
        let mut gaps = 0.0;
        for value in &values {
            let wanted = true_shares.get(value).copied().unwrap_or(0.0);
            let seen = got_shares.get(value).copied().unwrap_or(0.0);
            gaps += (wanted - seen).abs();
        }
        sum += gaps / values.len() as f64;
    }
    sum / attributes.len() as f64
}

/// The most common values, most common first. Equal counts are ordered by value.
fn top_values(attribute: &AttrStats, size: usize) -> Vec<&str> {
    let mut values: Vec<(&String, &u64)> = attribute.value_counts.iter().collect();
    values.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    values
        .into_iter()
        .take(size)
        .map(|(value, _)| value.as_str())
        .collect()
}

/// How many of the true top 3 values of each attribute are also in the top 3 found, from 0 to 1.
/// The result is the average over attributes.
pub fn top3_match(truth: &[AttrStats], got: &[AttrStats]) -> f64 {
    let attributes = attributes_with_values(truth);
    if attributes.is_empty() {
        return 1.0;
    }
    let mut sum = 0.0;
    for attribute in &attributes {
        let wanted = top_values(attribute, 3);
        let seen = match find(got, &attribute.name) {
            Some(found) => top_values(found, 3),
            None => Vec::new(),
        };
        let matches = wanted.iter().filter(|value| seen.contains(value)).count();
        sum += matches as f64 / wanted.len() as f64;
    }
    sum / attributes.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribute(name: &str, values: &[(&str, u64)]) -> AttrStats {
        let mut value_counts = HashMap::new();
        for (value, count) in values {
            value_counts.insert(value.to_string(), *count);
        }
        AttrStats {
            name: name.to_string(),
            covered: values.iter().map(|(_, count)| *count as usize).sum(),
            value_counts,
        }
    }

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

    fn truth_color() -> Vec<AttrStats> {
        vec![attribute(
            "Color",
            &[
                ("black", 1600),
                ("silver", 1000),
                ("red", 600),
                ("blue", 400),
                ("white", 400),
            ],
        )]
    }

    fn way_color() -> Vec<AttrStats> {
        vec![attribute(
            "Color",
            &[
                ("black", 8),
                ("red", 5),
                ("green", 4),
                ("silver", 2),
                ("blue", 1),
            ],
        )]
    }

    #[test]
    fn share_gap_of_the_worked_example_is_ten_points() {
        let gap = share_gap(&truth_color(), &way_color());
        assert!((gap - 10.0).abs() < 1e-9, "{gap}");
    }

    #[test]
    fn identical_counts_have_no_gap_and_a_full_match() {
        assert_eq!(share_gap(&truth_color(), &truth_color()), 0.0);
        assert_eq!(top3_match(&truth_color(), &truth_color()), 1.0);
    }

    #[test]
    fn counts_of_a_different_size_still_match_when_the_shares_do() {
        let small = vec![attribute(
            "Color",
            &[
                ("black", 16),
                ("silver", 10),
                ("red", 6),
                ("blue", 4),
                ("white", 4),
            ],
        )];
        assert!(share_gap(&truth_color(), &small) < 1e-9);
    }

    #[test]
    fn top3_match_of_the_worked_example_is_two_thirds() {
        let score = top3_match(&truth_color(), &way_color());
        assert!((score - 2.0 / 3.0).abs() < 1e-9, "{score}");
    }

    #[test]
    fn a_missing_attribute_scores_zero_match_and_full_gap_of_each_value() {
        let nothing = vec![attribute("Color", &[])];
        assert_eq!(top3_match(&truth_color(), &nothing), 0.0);
        // The true shares are 40, 25, 15, 10 and 10, and the found shares are all 0.
        assert!((share_gap(&truth_color(), &nothing) - 20.0).abs() < 1e-9);
    }

    #[test]
    fn attributes_without_true_values_are_left_out_of_the_average() {
        let mut truth = truth_color();
        truth.push(attribute("Size", &[]));
        assert_eq!(top3_match(&truth, &truth_color()), 1.0);
    }

    #[test]
    fn fewer_than_three_true_values_are_compared_as_they_are() {
        let truth = vec![attribute("Material", &[("steel", 5), ("brass", 3)])];
        let got = vec![attribute(
            "Material",
            &[("steel", 1), ("brass", 1), ("zinc", 1)],
        )];
        assert_eq!(top3_match(&truth, &got), 1.0);
    }

    #[test]
    fn counting_results_keeps_only_panel_attributes() {
        let a = product(&[("Color", "red"), ("Brand", "x")]);
        let b = product(&[("Color", "red")]);
        let c = product(&[("Color", "blue"), ("Size", "L")]);
        let panel = vec![attribute("Color", &[])];
        let counted = count_results(&[&a, &b, &c], &panel);
        assert_eq!(counted.len(), 1);
        assert_eq!(counted[0].covered, 3);
        assert_eq!(counted[0].value_counts["red"], 2);
    }

    #[test]
    fn facet_answers_become_counts_in_panel_order() {
        let panel = vec![attribute("Color", &[]), attribute("Size", &[])];
        let answers = vec![
            vec![Count {
                tag: "red".to_string(),
                count: 4,
            }],
            Vec::new(),
        ];
        let stats = stats_from_facets(&panel, answers);
        assert_eq!(stats[0].name, "Color");
        assert_eq!(stats[0].value_counts["red"], 4);
        assert_eq!(stats[1].name, "Size");
        assert!(stats[1].value_counts.is_empty());
    }

    #[test]
    fn the_most_common_category_wins_and_ties_go_to_the_first_seen() {
        let seen: Vec<String> = ["b", "a", "a", "b", "c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(most_common_category(&seen).unwrap(), "b");
        assert_eq!(most_common_category(&[]), None);
    }
}
