//! Design C: attribute names share a small set of indexed fields.
//!
//! Each page has a list of navigational attributes: the ones its panel can show.
//! The list of a category path is the lists of its pages together, top level first.
//! Two names can share a field only if they are never in the list of one path.
//! So a page never has two navigational names in one field.
//! A product stores each value as "name|value" in the field of its name.
//! Only navigational names have a field. The other attributes are not stored.
use crate::coloring::color_dsatur;
use crate::compare::Count;
use crate::naming::{attr_tag, escape_name};
use crate::panel::{attribute_stats, pick_panel};
use crate::types::{MAX_LEVEL, Page, Product};
use std::collections::{HashMap, HashSet};

/// How many attributes a page lists. It is the longest panel any experiment asks for.
pub const NAVIGATIONAL_SIZE: usize = 20;

const FIELD_PREFIX: &str = "facet_";

/// The field with this number, for example 7 -> "facet_07".
pub fn shared_field_name(index: usize) -> String {
    format!("{FIELD_PREFIX}{index:02}")
}

/// The text stored in the field. The escaped name has no '|', so the first '|' ends the name.
pub fn shared_value(name: &str, value: &str) -> String {
    format!("{}|{value}", escape_name(name))
}

/// The start of every stored value of this attribute name.
pub fn shared_prefix(name: &str) -> String {
    format!("{}|", escape_name(name))
}

/// Which field holds each attribute name.
#[derive(Clone)]
pub struct Assignment {
    field_of: HashMap<String, usize>,
    field_count: usize,
    /// The navigational attributes of each page, most common first.
    navigational: HashMap<Page, Vec<String>>,
    /// The most names in the list of one path. No assignment can use fewer fields.
    pub largest_group: usize,
}

impl Assignment {
    pub fn field_count(&self) -> usize {
        self.field_count
    }

    pub fn name_count(&self) -> usize {
        self.field_of.len()
    }

    /// The field number of a name, if it has one.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.field_of.get(name).copied()
    }

    /// The field of a name. Every name of the data has one, and E6 adds its new name.
    pub fn field(&self, name: &str) -> String {
        let index = self
            .index_of(name)
            .expect("every attribute name has a shared field");
        shared_field_name(index)
    }

    /// All fields, in order.
    pub fn fields(&self) -> Vec<String> {
        let mut fields = Vec::new();
        for index in 0..self.field_count {
            fields.push(shared_field_name(index));
        }
        fields
    }

    /// The lowest field that none of these names uses. If all are used, a new field number.
    pub fn free_field(&self, names: &[String]) -> usize {
        let mut used = vec![false; self.field_count];
        for name in names {
            if let Some(index) = self.index_of(name) {
                used[index] = true;
            }
        }
        for (index, is_used) in used.iter().enumerate() {
            if !*is_used {
                return index;
            }
        }
        self.field_count
    }

    /// The navigational names of the paths of these products, without repeats, sorted.
    /// A new attribute must not share a field with any of them.
    pub fn names_in_paths_of(&self, products: &[&Product]) -> Vec<String> {
        let mut names: HashSet<&str> = HashSet::new();
        for product in products {
            for name in path_names(&self.navigational, product) {
                names.insert(name);
            }
        }
        let mut sorted: Vec<String> = names.into_iter().map(|name| name.to_string()).collect();
        sorted.sort();
        sorted
    }

    /// Gives a new name a field. The number is an existing field or the next new one.
    pub fn add_name(&mut self, name: &str, index: usize) {
        assert!(
            index <= self.field_count,
            "a new field must be the next one"
        );
        self.field_of.insert(name.to_string(), index);
        if index == self.field_count {
            self.field_count += 1;
        }
    }
}

/// The pages of a path, top level first.
fn path_pages(product: &Product) -> Vec<Page> {
    let mut pages = Vec::new();
    for level in 1..=MAX_LEVEL {
        if let Some(value) = product.categories.get(level - 1) {
            pages.push(Page {
                level,
                value: value.clone(),
            });
        }
    }
    pages
}

/// The navigational names of every page of the product's path.
fn path_names<'a>(navigational: &'a HashMap<Page, Vec<String>>, product: &Product) -> Vec<&'a str> {
    let mut names = Vec::new();
    for page in path_pages(product) {
        if let Some(list) = navigational.get(&page) {
            for name in list {
                names.push(name.as_str());
            }
        }
    }
    names
}

/// For every page, the attributes its panel can show: the most common ones, up to the size.
fn navigational_lists(products: &[Product]) -> HashMap<Page, Vec<String>> {
    let mut by_page: HashMap<Page, Vec<&Product>> = HashMap::new();
    for product in products {
        for page in path_pages(product) {
            by_page.entry(page).or_default().push(product);
        }
    }
    let mut lists = HashMap::new();
    for (page, in_page) in by_page {
        let panel = pick_panel(&attribute_stats(&in_page), NAVIGATIONAL_SIZE);
        let names: Vec<String> = panel.into_iter().map(|attribute| attribute.name).collect();
        lists.insert(page, names);
    }
    lists
}

/// The graph of "in the list of one path": the names, and which pairs must not share a field.
pub struct ConflictGraph {
    /// The navigational names, sorted. A name's number is its place here.
    pub names: Vec<String>,
    /// `together[a][b]` is true when names `a` and `b` are in the list of one path.
    pub together: Vec<Vec<bool>>,
    /// The numbers of the names in the longest path list. They all meet each other,
    /// so no assignment can use fewer fields than this many.
    pub largest_group: Vec<usize>,
    navigational: HashMap<Page, Vec<String>>,
}

/// Builds the graph from the products. This part is tested, not verified in Lean.
pub fn conflict_graph(products: &[Product]) -> ConflictGraph {
    let navigational = navigational_lists(products);
    let mut names: Vec<&str> = Vec::new();
    for list in navigational.values() {
        for name in list {
            names.push(name);
        }
    }
    names.sort();
    names.dedup();
    let mut number_of: HashMap<&str, usize> = HashMap::new();
    for (number, name) in names.iter().enumerate() {
        number_of.insert(name, number);
    }

    // One list of name numbers for each distinct path.
    let mut paths: HashSet<&[String]> = HashSet::new();
    for product in products {
        paths.insert(&product.categories);
    }
    let count = names.len();
    let mut together = vec![vec![false; count]; count];
    let mut largest_group: Vec<usize> = Vec::new();
    for path in paths {
        let in_path = Product {
            asin: String::new(),
            attributes: Vec::new(),
            categories: path.to_vec(),
        };
        let mut group: Vec<usize> = Vec::new();
        for name in path_names(&navigational, &in_path) {
            group.push(number_of[name]);
        }
        group.sort();
        group.dedup();
        for &a in &group {
            for &b in &group {
                if a != b {
                    together[a][b] = true;
                }
            }
        }
        // On a tie the smaller list wins, so the result does not depend on the hash order.
        if group.len() > largest_group.len()
            || (group.len() == largest_group.len() && group < largest_group)
        {
            largest_group = group;
        }
    }
    ConflictGraph {
        names: names.iter().map(|name| name.to_string()).collect(),
        together,
        largest_group,
        navigational,
    }
}

/// How many rows of the table go in one Lean definition. Lean is slow on one huge list literal.
const LEAN_CHUNK_ROWS: usize = 20;

/// The conflict graph as Lean source, for the proofs in `proofs/Proofs`.
/// Each name is a number. `adjacent[a]` lists the names that must not share a field with `a`.
pub fn lean_graph_text(graph: &ConflictGraph) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    let _ = writeln!(
        text,
        "-- GENERATED by `facets_bench lean-graph` from the real data. Never edit by hand."
    );
    let _ = writeln!(
        text,
        "-- {} names. The longest path list has {} names.",
        graph.names.len(),
        graph.largest_group.len()
    );
    let _ = writeln!(text, "set_option maxRecDepth 100000\n");
    let _ = writeln!(text, "namespace RealGraph\n");
    let _ = writeln!(
        text,
        "/-- The navigational names, sorted. A name's number is its place here. -/"
    );
    let _ = writeln!(text, "def names : List String := [");
    for name in &graph.names {
        let _ = writeln!(text, "  {name:?},");
    }
    let _ = writeln!(text, "]\n");
    let rows: Vec<String> = graph
        .together
        .iter()
        .map(|row| {
            let list: Vec<String> = (0..row.len())
                .filter(|&b| row[b])
                .map(|b| b.to_string())
                .collect();
            format!("  [{}],", list.join(", "))
        })
        .collect();
    let chunks: Vec<&[String]> = rows.chunks(LEAN_CHUNK_ROWS).collect();
    for (number, chunk) in chunks.iter().enumerate() {
        let _ = writeln!(text, "def adjacentPart{number} : List (List Nat) := [");
        for row in *chunk {
            let _ = writeln!(text, "{row}");
        }
        let _ = writeln!(text, "]\n");
    }
    let parts: Vec<String> = (0..chunks.len())
        .map(|number| format!("adjacentPart{number}"))
        .collect();
    let joined = if parts.is_empty() {
        "[]".to_string()
    } else {
        parts.join(" ++ ")
    };
    let _ = writeln!(
        text,
        "/-- `adjacent[a]` lists the names in the list of one path with name `a`. -/"
    );
    let _ = writeln!(text, "def adjacent : List (List Nat) :=\n  {joined}\n");
    let _ = writeln!(text, "/-- The names of the longest path list. -/");
    let group: Vec<String> = graph.largest_group.iter().map(|n| n.to_string()).collect();
    let _ = writeln!(text, "def largestGroup : List Nat := [{}]\n", group.join(", "));
    let _ = writeln!(text, "end RealGraph");
    text
}

/// Gives every navigational name a field, so that the names of one path never share a field.
/// It colors the conflict graph with the DSATUR rule.
/// The result is the same every time for the same products.
pub fn assign_fields(products: &[Product]) -> Assignment {
    let graph = conflict_graph(products);
    let largest_group = graph.largest_group.len();
    let names = graph.names;
    let together = graph.together;
    let navigational = graph.navigational;

    // DSATUR, in `coloring.rs`: the part we prove in Lean.
    let coloring = color_dsatur(&together);
    let field_count = coloring.count;
    let field_of_number = coloring.colors;

    let mut field_of = HashMap::new();
    for (number, name) in names.iter().enumerate() {
        field_of.insert(name.to_string(), field_of_number[number]);
    }
    Assignment {
        field_of,
        field_count,
        navigational,
        largest_group,
    }
}

/// What a facet request on a shared field returns holds the values of every name in that field.
/// This keeps the values of one attribute and gives them back as bare values.
pub fn values_of_attribute(hits: Vec<Count>, attribute: &str) -> Vec<Count> {
    let prefix = shared_prefix(attribute);
    let mut kept = Vec::new();
    for hit in hits {
        if let Some(value) = hit.tag.strip_prefix(&prefix) {
            kept.push(Count {
                tag: value.to_string(),
                count: hit.count,
            });
        }
    }
    kept
}

/// The same as `values_of_attribute`, with "name=value" tags.
pub fn counts_of_attribute(hits: Vec<Count>, attribute: &str) -> Vec<Count> {
    let mut kept = values_of_attribute(hits, attribute);
    for count in &mut kept {
        count.tag = attr_tag(attribute, &count.tag);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product(categories: &[&str], names: &[&str]) -> Product {
        Product {
            asin: String::new(),
            attributes: names
                .iter()
                .map(|name| (name.to_string(), "v".to_string()))
                .collect(),
            categories: categories.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn count(tag: &str, count: u64) -> Count {
        Count {
            tag: tag.to_string(),
            count,
        }
    }

    fn edges_of(graph: &ConflictGraph) -> Vec<(usize, usize)> {
        let mut edges = Vec::new();
        for (a, row) in graph.together.iter().enumerate() {
            for (b, &flag) in row.iter().enumerate() {
                if flag {
                    edges.push((a, b));
                }
            }
        }
        edges
    }

    #[test]
    fn the_graph_joins_exactly_the_names_of_one_path() {
        let products = vec![
            product(&["A", "B"], &["y", "x"]),
            product(&["C", "D"], &["z"]),
        ];
        let graph = conflict_graph(&products);
        assert_eq!(graph.names, vec!["x", "y", "z"]);
        assert_eq!(edges_of(&graph), vec![(0, 1), (1, 0)]);
        assert_eq!(graph.largest_group, vec![0, 1]);
    }

    #[test]
    fn the_table_is_square_symmetric_and_has_no_self_edges() {
        let products = vec![
            product(&["A", "B"], &["x", "y", "z"]),
            product(&["A", "C"], &["w", "x", "v"]),
            product(&["D", "E"], &["z", "u"]),
        ];
        let graph = conflict_graph(&products);
        let size = graph.names.len();
        assert_eq!(graph.together.len(), size);
        for a in 0..size {
            assert_eq!(graph.together[a].len(), size);
            assert!(!graph.together[a][a]);
            for b in 0..size {
                assert_eq!(graph.together[a][b], graph.together[b][a]);
            }
        }
    }

    #[test]
    fn a_page_list_joins_the_paths_below_it() {
        // Page A lists all four names, so every name meets every other name.
        let products = vec![
            product(&["A", "B"], &["x", "y"]),
            product(&["A", "C"], &["z", "w"]),
        ];
        let graph = conflict_graph(&products);
        assert_eq!(edges_of(&graph).len(), 4 * 3);
        assert_eq!(graph.largest_group, vec![0, 1, 2, 3]);
    }

    #[test]
    fn the_largest_group_is_a_clique_of_the_longest_path_list() {
        let products = vec![
            product(&["A", "B"], &["x", "y", "z"]),
            product(&["C", "D"], &["z", "w"]),
        ];
        let graph = conflict_graph(&products);
        assert_eq!(graph.largest_group.len(), 3);
        for &a in &graph.largest_group {
            for &b in &graph.largest_group {
                assert!(a == b || graph.together[a][b]);
            }
        }
        // The group is the same on every call.
        assert_eq!(conflict_graph(&products).largest_group, graph.largest_group);
    }

    /// The rows of the `adjacent` definition, read back from the Lean text.
    fn adjacent_from_text(text: &str) -> Vec<Vec<usize>> {
        let joined = text
            .lines()
            .skip_while(|line| !line.starts_with("def adjacent :"))
            .nth(1)
            .expect("adjacent has a body")
            .trim()
            .to_string();
        let mut rows = Vec::new();
        for part in joined.split(" ++ ") {
            let header = format!("def {part} :");
            let mut inside = false;
            for line in text.lines() {
                if line.starts_with(&header) {
                    inside = true;
                } else if inside && line == "]" {
                    break;
                } else if inside {
                    let list = line.trim().trim_end_matches(',');
                    let list = list.trim_start_matches('[').trim_end_matches(']');
                    let row: Vec<usize> = list
                        .split(", ")
                        .filter(|text| !text.is_empty())
                        .map(|text| text.parse().unwrap())
                        .collect();
                    rows.push(row);
                }
            }
        }
        rows
    }

    #[test]
    fn the_lean_text_lists_exactly_the_edges_of_the_graph() {
        // 47 names: more than two chunks of rows, so the chunks and their order are tested.
        let size = 47;
        let mut together = vec![vec![false; size]; size];
        for a in 0..size {
            for b in (a + 1)..size {
                if (a * 7 + b * 3) % 5 == 0 {
                    together[a][b] = true;
                    together[b][a] = true;
                }
            }
        }
        let graph = ConflictGraph {
            names: (0..size).map(|number| format!("name {number}")).collect(),
            together,
            largest_group: vec![0, 5, 10],
            navigational: HashMap::new(),
        };
        let text = lean_graph_text(&graph);
        let expected: Vec<Vec<usize>> = graph
            .together
            .iter()
            .map(|row| (0..size).filter(|&b| row[b]).collect())
            .collect();
        assert_eq!(adjacent_from_text(&text), expected);
        assert!(text.contains("def adjacentPart2 :"));
        assert!(!text.contains("def adjacentPart3 :"));
        assert!(text.contains("def largestGroup : List Nat := [0, 5, 10]"));
        assert!(text.contains("  \"name 0\",\n"));
        assert!(text.contains("  \"name 46\",\n"));
        assert!(text.contains("-- 47 names. The longest path list has 3 names."));
    }

    #[test]
    fn the_lean_text_of_an_empty_graph_is_still_valid() {
        let graph = conflict_graph(&[]);
        let text = lean_graph_text(&graph);
        assert!(text.contains("def adjacent : List (List Nat) :=\n  []"));
        assert!(text.contains("def largestGroup : List Nat := []"));
    }

    #[test]
    fn field_names_have_two_digits() {
        assert_eq!(shared_field_name(0), "facet_00");
        assert_eq!(shared_field_name(27), "facet_27");
    }

    #[test]
    fn stored_values_start_with_the_escaped_name() {
        assert_eq!(shared_value("Brand name", "Acme|2"), "Brand_032name|Acme|2");
        assert_eq!(shared_prefix("Brand name"), "Brand_032name|");
    }

    #[test]
    fn names_of_one_path_get_different_fields() {
        let products = vec![product(&["A", "B"], &["x", "y", "z"])];
        let assignment = assign_fields(&products);
        let fields = [
            assignment.index_of("x"),
            assignment.index_of("y"),
            assignment.index_of("z"),
        ];
        assert_ne!(fields[0], fields[1]);
        assert_ne!(fields[0], fields[2]);
        assert_ne!(fields[1], fields[2]);
        assert_eq!(assignment.largest_group, 3);
        assert_eq!(assignment.field_count(), 3);
    }

    #[test]
    fn names_of_different_trees_can_share_a_field() {
        let products = vec![
            product(&["A", "B"], &["x", "y"]),
            product(&["C", "D"], &["z", "w"]),
        ];
        let assignment = assign_fields(&products);
        assert_eq!(assignment.field_count(), 2);
        assert_eq!(assignment.largest_group, 2);
    }

    #[test]
    fn the_top_level_list_conflicts_with_every_path_below_it() {
        // Page A lists all four names, so they are all in the list of both paths.
        let products = vec![
            product(&["A", "B"], &["x", "y"]),
            product(&["A", "C"], &["z", "w"]),
        ];
        let assignment = assign_fields(&products);
        assert_eq!(assignment.field_count(), 4);
    }

    #[test]
    fn names_of_one_path_through_different_products_still_conflict() {
        let products = vec![product(&["A", "B"], &["x"]), product(&["A", "B"], &["y"])];
        let assignment = assign_fields(&products);
        assert_ne!(assignment.index_of("x"), assignment.index_of("y"));
    }

    #[test]
    fn a_name_that_no_page_lists_has_no_field() {
        let many: Vec<String> = (0..NAVIGATIONAL_SIZE + 1)
            .map(|number| format!("n{number:02}"))
            .collect();
        let names: Vec<&str> = many.iter().map(|name| name.as_str()).collect();
        let mut products = vec![product(&["A", "B"], &names)];
        // The last name is the rarest, so it is cut off.
        products.push(product(&["A", "B"], &names[..NAVIGATIONAL_SIZE]));
        let assignment = assign_fields(&products);
        assert!(assignment.index_of("n00").is_some());
        assert!(assignment.index_of(&many[NAVIGATIONAL_SIZE]).is_none());
    }

    #[test]
    fn the_assignment_is_the_same_every_time() {
        let products = vec![
            product(&["A", "B"], &["x", "y", "z"]),
            product(&["C", "D"], &["z", "w", "v"]),
        ];
        let first = assign_fields(&products);
        let second = assign_fields(&products);
        for name in ["x", "y", "z", "w", "v"] {
            assert_eq!(first.index_of(name), second.index_of(name));
        }
    }

    #[test]
    fn a_new_name_takes_the_lowest_free_field() {
        let products = vec![product(&["A"], &["x", "y"])];
        let mut assignment = assign_fields(&products);
        let x = assignment.index_of("x").unwrap();
        let y = assignment.index_of("y").unwrap();
        // Conflicts with x only: it may use y's field.
        let free = assignment.free_field(&["x".to_string()]);
        assert_eq!(free, y);
        // Conflicts with both: it needs a new field.
        let free = assignment.free_field(&["x".to_string(), "y".to_string()]);
        assert_eq!(free, 2);
        assignment.add_name("new", free);
        assert_eq!(assignment.field_count(), 3);
        assert_eq!(assignment.field("new"), "facet_02");
        assert_ne!(x, y);
    }

    #[test]
    fn names_in_paths_of_come_from_the_lists_of_those_paths() {
        let products = vec![
            product(&["A", "B"], &["x", "y"]),
            product(&["C", "D"], &["z"]),
        ];
        let assignment = assign_fields(&products);
        let with = vec![&products[0]];
        assert_eq!(assignment.names_in_paths_of(&with), vec!["x", "y"]);
    }

    #[test]
    fn only_the_values_of_the_attribute_are_kept() {
        let hits = vec![
            count("Color|red", 3),
            count("Brand|Acme", 5),
            count("Color|green|dark", 1),
        ];
        let kept = counts_of_attribute(hits, "Color");
        assert_eq!(
            kept,
            vec![count("Color=red", 3), count("Color=green|dark", 1)]
        );
    }

    #[test]
    fn bare_values_have_no_name_in_front() {
        let hits = vec![count("Color|red", 3), count("Brand|Acme", 5)];
        assert_eq!(values_of_attribute(hits, "Color"), vec![count("red", 3)]);
    }

    #[test]
    fn a_name_that_starts_like_another_is_not_confused_with_it() {
        let hits = vec![count("Color-light|red", 2), count("Color|blue", 4)];
        let kept = counts_of_attribute(hits, "Color");
        assert_eq!(kept, vec![count("Color=blue", 4)]);
    }
}
