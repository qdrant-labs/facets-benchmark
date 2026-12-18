/// Nearest-rank percentile. `percent` is from 1 to 100. Returns None for an empty list.
pub fn percentile(values: &[u64], percent: usize) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort();
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    Some(sorted[rank - 1])
}

/// Nearest-rank percentile of scores. `percent` is from 1 to 100. Returns None for an empty list.
pub fn percentile_of_scores(values: &[f64], percent: usize) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    Some(sorted[rank - 1])
}

/// The average of a list of scores. Returns None for an empty list.
pub fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<f64>() / values.len() as f64)
}

/// The numbers we report for a list of latencies.
pub struct Summary {
    pub min: u64,
    pub p50: u64,
    pub p95: u64,
    pub p99: u64,
    pub max: u64,
}

/// Returns None for an empty list.
pub fn summarize(values: &[u64]) -> Option<Summary> {
    let mut sorted = values.to_vec();
    sorted.sort();
    Some(Summary {
        min: *sorted.first()?,
        p50: percentile(&sorted, 50)?,
        p95: percentile(&sorted, 95)?,
        p99: percentile(&sorted, 99)?,
        max: *sorted.last()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_of_one_to_hundred() {
        let values: Vec<u64> = (1..=100).rev().collect();
        let summary = summarize(&values).unwrap();
        assert_eq!(summary.min, 1);
        assert_eq!(summary.p50, 50);
        assert_eq!(summary.p95, 95);
        assert_eq!(summary.p99, 99);
        assert_eq!(summary.max, 100);
    }

    #[test]
    fn empty_list_has_no_summary() {
        assert!(summarize(&[]).is_none());
    }

    #[test]
    fn median_and_p95_of_one_to_hundred() {
        let values: Vec<u64> = (1..=100).collect();
        assert_eq!(percentile(&values, 50), Some(50));
        assert_eq!(percentile(&values, 95), Some(95));
        assert_eq!(percentile(&values, 100), Some(100));
    }

    #[test]
    fn order_of_input_does_not_matter() {
        assert_eq!(percentile(&[5, 1, 3], 50), Some(3));
    }

    #[test]
    fn one_value_is_every_percentile() {
        assert_eq!(percentile(&[7], 1), Some(7));
        assert_eq!(percentile(&[7], 99), Some(7));
    }

    #[test]
    fn empty_list_has_no_percentile() {
        assert_eq!(percentile(&[], 50), None);
    }

    #[test]
    fn scores_have_a_mean_and_percentiles() {
        let scores: Vec<f64> = (1..=100).map(|n| n as f64).collect();
        assert_eq!(mean(&scores), Some(50.5));
        assert_eq!(percentile_of_scores(&scores, 50), Some(50.0));
        assert_eq!(percentile_of_scores(&scores, 95), Some(95.0));
        assert_eq!(mean(&[]), None);
        assert_eq!(percentile_of_scores(&[], 50), None);
    }
}
