use facets_core::compare::Gap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const HEADER: &str = "experiment,design,category,category_size,panel_size,active_filters,matching_products,concurrency,repeat,client_latency_ms,server_latency_ms,status,qdrant_version";

/// All measured runs of one design on one page.
pub struct Runs<'a> {
    pub experiment: &'a str,
    pub design: &'a str,
    pub category: &'a str,
    pub category_size: usize,
    pub panel_size: usize,
    pub active_filters: usize,
    pub matching_products: usize,
    pub client_latencies_us: &'a [u64],
    pub server_latencies_us: &'a [u64],
    /// True if Qdrant stopped a request at the time limit. This adds one row with status `timeout`.
    pub timed_out: bool,
    pub qdrant_version: &'a str,
}

const ACCURACY_HEADER: &str = "experiment,design,category,active_filters,attribute,values,wrong_values,biggest_gap,biggest_gap_percent";

/// How far approximate counts are from the true counts, for one attribute.
pub struct AccuracyRow<'a> {
    pub experiment: &'a str,
    pub design: &'a str,
    pub category: &'a str,
    pub active_filters: usize,
    pub gap: &'a Gap,
}

/// Microseconds as milliseconds with three decimals, for example 12345 -> "12.345".
pub fn ms(micros: u64) -> String {
    format!("{}.{:03}", micros / 1000, micros % 1000)
}

/// Appends one row per finished repeat, and one more row if a request timed out. Writes the header first if the file is new.
pub fn append_runs(path: &str, runs: &Runs) -> std::io::Result<()> {
    if let Some(folder) = Path::new(path).parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    if file.metadata()?.len() == 0 {
        writeln!(file, "{HEADER}")?;
    }
    // The concurrency column is always 1: E1 to E3 use one shopper at a time.
    for (index, client) in runs.client_latencies_us.iter().enumerate() {
        let server = runs.server_latencies_us[index];
        writeln!(
            file,
            "{},{},{},{},{},{},{},1,{},{},{},ok,{}",
            runs.experiment,
            runs.design,
            quote(runs.category),
            runs.category_size,
            runs.panel_size,
            runs.active_filters,
            runs.matching_products,
            index + 1,
            ms(*client),
            ms(server),
            runs.qdrant_version,
        )?;
    }
    if runs.timed_out {
        let repeat = runs.client_latencies_us.len() + 1;
        writeln!(
            file,
            "{},{},{},{},{},{},{},1,{repeat},,,timeout,{}",
            runs.experiment,
            runs.design,
            quote(runs.category),
            runs.category_size,
            runs.panel_size,
            runs.active_filters,
            runs.matching_products,
            runs.qdrant_version,
        )?;
    }
    Ok(())
}

/// Appends one row per attribute. Writes the header first if the file is new.
pub fn append_accuracy(path: &str, rows: &[AccuracyRow]) -> std::io::Result<()> {
    if let Some(folder) = Path::new(path).parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    if file.metadata()?.len() == 0 {
        writeln!(file, "{ACCURACY_HEADER}")?;
    }
    for row in rows {
        writeln!(
            file,
            "{},{},{},{},{},{},{},{},{:.2}",
            row.experiment,
            row.design,
            quote(row.category),
            row.active_filters,
            quote(&row.gap.attribute),
            row.gap.values,
            row.gap.wrong_values,
            row.gap.biggest_gap,
            row.gap.biggest_gap_percent,
        )?;
    }
    Ok(())
}

/// Appends ready-made lines. Writes the header first if the file is new.
pub fn append_lines(path: &str, header: &str, lines: &[String]) -> std::io::Result<()> {
    if let Some(folder) = Path::new(path).parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    if file.metadata()?.len() == 0 {
        writeln!(file, "{header}")?;
    }
    for line in lines {
        writeln!(file, "{line}")?;
    }
    Ok(())
}

/// Quotes a text field when it holds a comma, a quote or a line break.
pub fn quote(text: &str) -> String {
    if text.contains([',', '"', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}
