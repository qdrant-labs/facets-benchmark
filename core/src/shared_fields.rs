//! Design C: attribute names share a small set of indexed fields.
//!
//! Each page has a list of navigational attributes: the ones its panel can show.
//! The list of a category path is the lists of its pages together, top level first.
//! Two names can share a field only if they are never in the list of one path.
//! So a page never has two navigational names in one field.
//! A product stores each value as "name|value" in the field of its name.
//! Only navigational names have a field. The other attributes are not stored.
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

/// Gives every navigational name a field, so that the names of one path never share a field.
/// It colors the graph of "in the list of one path" with the DSATUR rule.
/// The result is the same every time for the same products.
pub fn assign_fields(products: &[Product]) -> Assignment {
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
    let mut largest_group = 0;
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
        largest_group = largest_group.max(group.len());
        for &a in &group {
            for &b in &group {
                if a != b {
                    together[a][b] = true;
                }
            }
        }
    }

    // DSATUR: the next name is the one whose neighbors use the most different fields.
    // Ties go to the name with more neighbors, then to the lower number.
    let mut degree = vec![0; count];
    for (a, row) in together.iter().enumerate() {
        degree[a] = row.iter().filter(|&&flag| flag).count();
    }
    let mut field_of_number: Vec<Option<usize>> = vec![None; count];
    let mut seen_around: Vec<Vec<bool>> = vec![Vec::new(); count];
    let mut field_count = 0;
    for _ in 0..count {
        let mut next = None;
        let mut best = (0, 0);
        for number in 0..count {
            if field_of_number[number].is_some() {
                continue;
            }
            let different = seen_around[number].iter().filter(|&&seen| seen).count();
            let score = (different, degree[number]);
            if next.is_none() || score > best {
                next = Some(number);
                best = score;
            }
        }
        let number = next.unwrap();
        let field = seen_around[number]
            .iter()
            .position(|&seen| !seen)
            .unwrap_or(seen_around[number].len());
        field_of_number[number] = Some(field);
        field_count = field_count.max(field + 1);
        for other in 0..count {
            if !together[number][other] {
                continue;
            }
            if seen_around[other].len() <= field {
                seen_around[other].resize(field + 1, false);
            }
            seen_around[other][field] = true;
        }
    }

    let mut field_of = HashMap::new();
    for (number, name) in names.iter().enumerate() {
        field_of.insert(name.to_string(), field_of_number[number].unwrap());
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
