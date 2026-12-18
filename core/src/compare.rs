use crate::naming::{attr_tag, escape_name, tag_name_part};
use crate::panel::AttrStats;
use std::collections::HashMap;

/// How many products carry one "name=value" tag.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Count {
    pub tag: String,
    pub count: u64,
}

/// The exact answer for a panel, worked out from the data itself.
pub fn expected_counts(panel: &[AttrStats]) -> Vec<Count> {
    let mut counts = Vec::new();
    for attribute in panel {
        for (value, count) in &attribute.value_counts {
            counts.push(Count {
                tag: attr_tag(&attribute.name, value),
                count: *count,
            });
        }
    }
    counts
}

/// Design A returns every attribute. This keeps only the ones in the panel.
pub fn keep_panel_tags(got: Vec<Count>, panel: &[AttrStats]) -> Vec<Count> {
    let panel_names: Vec<String> = panel.iter().map(|a| escape_name(&a.name)).collect();
    let mut kept = Vec::new();
    for count in got {
        if panel_names
            .iter()
            .any(|name| name == tag_name_part(&count.tag))
        {
            kept.push(count);
        }
    }
    kept
}

/// True when both lists hold the same tags with the same counts, in any order.
pub fn counts_match(expected: &[Count], got: &[Count]) -> bool {
    to_map(expected) == to_map(got)
}

fn to_map(counts: &[Count]) -> HashMap<&str, u64> {
    let mut map = HashMap::new();
    for count in counts {
        map.insert(count.tag.as_str(), count.count);
    }
    map
}

/// How far the counts of one attribute are from the true counts.
#[derive(Debug, PartialEq)]
pub struct Gap {
    /// The escaped attribute name, as it appears in the tags.
    pub attribute: String,
    /// How many values the attribute has in the true counts.
    pub values: usize,
    /// How many of those values have a wrong count. A missing value is wrong.
    pub wrong_values: usize,
    /// The largest difference between a count and its true count.
    pub biggest_gap: u64,
    /// The same gap as a percentage of the true count. 100 if the true count is 0.
    pub biggest_gap_percent: f64,
}

/// Compares counts with the true counts, one result per attribute, sorted by name.
/// A tag that is not in the true counts is wrong too, and its true count is 0.
pub fn count_gaps(expected: &[Count], got: &[Count]) -> Vec<Gap> {
    let expected_map = to_map(expected);
    let got_map = to_map(got);

    // Every tag from either list, so that extra tags are not missed.
    let mut all_tags: Vec<&str> = expected_map.keys().copied().collect();
    for tag in got_map.keys() {
        if !expected_map.contains_key(tag) {
            all_tags.push(tag);
        }
    }
    // Sorted by attribute first, so that the tags of one attribute sit together.
    all_tags.sort_by_key(|tag| (tag_name_part(tag), *tag));

    let mut gaps: Vec<Gap> = Vec::new();
    for tag in all_tags {
        let true_count = expected_map.get(tag).copied().unwrap_or(0);
        let got_count = got_map.get(tag).copied().unwrap_or(0);
        let gap = true_count.abs_diff(got_count);
        let percent = if true_count == 0 {
            100.0
        } else {
            gap as f64 * 100.0 / true_count as f64
        };

        let attribute = tag_name_part(tag);
        if gaps.last().map(|g| g.attribute.as_str()) != Some(attribute) {
            gaps.push(Gap {
                attribute: attribute.to_string(),
                values: 0,
                wrong_values: 0,
                biggest_gap: 0,
                biggest_gap_percent: 0.0,
            });
        }
        let current = gaps.last_mut().unwrap();
        if expected_map.contains_key(tag) {
            current.values += 1;
        }
        if gap > 0 {
            current.wrong_values += 1;
        }
        if gap > current.biggest_gap {
            current.biggest_gap = gap;
        }
        if percent > current.biggest_gap_percent {
            current.biggest_gap_percent = percent;
        }
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(tag: &str, count: u64) -> Count {
        Count {
            tag: tag.to_string(),
            count,
        }
    }

    fn panel() -> Vec<AttrStats> {
        let mut value_counts = HashMap::new();
        value_counts.insert("red".to_string(), 2);
        vec![AttrStats {
            name: "Color".to_string(),
            covered: 2,
            value_counts,
        }]
    }

    #[test]
    fn order_does_not_matter() {
        let a = vec![count("x=1", 1), count("y=2", 2)];
        let b = vec![count("y=2", 2), count("x=1", 1)];
        assert!(counts_match(&a, &b));
    }

    #[test]
    fn different_counts_or_missing_tags_do_not_match() {
        let a = vec![count("x=1", 1)];
        assert!(!counts_match(&a, &[count("x=1", 2)]));
        assert!(!counts_match(&a, &[]));
    }

    #[test]
    fn design_a_result_is_cut_down_to_the_panel() {
        let got = vec![count("Color=red", 2), count("Brand=acme", 5)];
        let kept = keep_panel_tags(got, &panel());
        assert!(counts_match(&expected_counts(&panel()), &kept));
    }

    #[test]
    fn no_gap_when_counts_are_exact() {
        let a = vec![count("x=1", 4), count("x=2", 6)];
        let gaps = count_gaps(&a, &a);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].values, 2);
        assert_eq!(gaps[0].wrong_values, 0);
        assert_eq!(gaps[0].biggest_gap, 0);
    }

    #[test]
    fn gap_is_the_biggest_difference_per_attribute() {
        let expected = vec![count("x=1", 10), count("x=2", 20), count("y=1", 5)];
        let got = vec![count("x=1", 9), count("x=2", 20), count("y=1", 5)];
        let gaps = count_gaps(&expected, &got);
        assert_eq!(gaps.len(), 2);
        assert_eq!(gaps[0].attribute, "x");
        assert_eq!(gaps[0].wrong_values, 1);
        assert_eq!(gaps[0].biggest_gap, 1);
        assert_eq!(gaps[0].biggest_gap_percent, 10.0);
        assert_eq!(gaps[1].wrong_values, 0);
    }

    #[test]
    fn missing_and_extra_values_are_wrong() {
        let expected = vec![count("x=1", 10)];
        let got = vec![count("x=2", 3)];
        let gaps = count_gaps(&expected, &got);
        assert_eq!(gaps[0].values, 1);
        assert_eq!(gaps[0].wrong_values, 2);
        assert_eq!(gaps[0].biggest_gap, 10);
        assert_eq!(gaps[0].biggest_gap_percent, 100.0);
    }
}
