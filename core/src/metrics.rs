/// One line of Prometheus text: the labels between the braces, and the value.
#[derive(Debug, PartialEq)]
pub struct Series {
    pub labels: String,
    pub value: f64,
}

/// All series of one metric in Prometheus text, for example
/// `container_cpu_usage_seconds_total{container="qdrant"} 12.5`.
/// Comment lines and other metrics are skipped.
pub fn series(text: &str, name: &str) -> Vec<Series> {
    let mut found = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix(name) else {
            continue;
        };
        // The name must end here, so `name_total` does not match `name`.
        let (labels, after) = match rest.chars().next() {
            Some('{') => match line.rfind('}') {
                Some(end) => (&line[name.len() + 1..end], &line[end + 1..]),
                None => continue,
            },
            Some(' ') => ("", rest),
            _ => continue,
        };
        // After the labels come the value, and sometimes a timestamp.
        let Some(value) = after.split_whitespace().next() else {
            continue;
        };
        if let Ok(value) = value.parse::<f64>() {
            found.push(Series {
                labels: labels.to_string(),
                value,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_labels_and_value() {
        let text = "# HELP x y\nx_total{a=\"1\",b=\"two words\"} 386460.5 1700000000\nx_total{a=\"2\"} 3\n";
        let found = series(text, "x_total");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].labels, "a=\"1\",b=\"two words\"");
        assert_eq!(found[0].value, 386460.5);
        assert_eq!(found[1].value, 3.0);
    }

    #[test]
    fn reads_a_metric_without_labels() {
        let found = series("memory_bytes 1.5e3\n", "memory_bytes");
        assert_eq!(
            found,
            vec![Series {
                labels: String::new(),
                value: 1500.0
            }]
        );
    }

    #[test]
    fn a_longer_name_does_not_match() {
        assert!(series("x_total_more 1\nx_totals{a=\"1\"} 2\n", "x_total").is_empty());
    }
}
