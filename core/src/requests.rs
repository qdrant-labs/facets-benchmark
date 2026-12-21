use crate::naming::{attr_tag, field_name};
use crate::plan::Scenario;
use crate::shared_fields::{Assignment, shared_value};
use crate::types::Page;

pub const ATTRS_FIELD: &str = "attrs";

/// "This field has this value." Used for the page and for every click.
pub struct FieldMatch {
    pub field: String,
    pub value: String,
}

/// One facet request, as plain data. The shell turns it into JSON.
pub struct FacetRequest {
    /// The field to count values of.
    pub field: String,
    /// The browse page, then one match for each click. A product must pass all of them.
    pub filters: Vec<FieldMatch>,
    pub limit: usize,
    pub exact: bool,
}

/// The payload field that holds the category at one level.
pub fn page_field(level: usize) -> String {
    format!("cat_l{level}")
}

fn page_match(page: &Page) -> FieldMatch {
    FieldMatch {
        field: page_field(page.level),
        value: page.value.clone(),
    }
}

/// Qdrant does not accept a limit of zero.
fn at_least_one(limit: usize) -> usize {
    limit.max(1)
}

/// Design A: one request counts every "name=value" string of the matching products.
/// A click is a match on the `attrs` list.
pub fn request_a(scenario: &Scenario, exact: bool) -> FacetRequest {
    let mut filters = vec![page_match(&scenario.page)];
    for click in &scenario.filters {
        filters.push(FieldMatch {
            field: ATTRS_FIELD.to_string(),
            value: attr_tag(&click.name, &click.value),
        });
    }
    FacetRequest {
        field: ATTRS_FIELD.to_string(),
        filters,
        limit: at_least_one(scenario.distinct_pairs),
        exact,
    }
}

/// Design B: one request for each attribute of the panel. A click is a match on that attribute's field.
pub fn requests_b(scenario: &Scenario, exact: bool) -> Vec<FacetRequest> {
    let mut requests = Vec::new();
    for attribute in &scenario.panel {
        let mut filters = vec![page_match(&scenario.page)];
        for click in &scenario.filters {
            filters.push(FieldMatch {
                field: field_name(&click.name),
                value: click.value.clone(),
            });
        }
        requests.push(FacetRequest {
            field: field_name(&attribute.name),
            filters,
            limit: at_least_one(attribute.value_counts.len()),
            exact,
        });
    }
    requests
}

/// Design C: one request for each attribute of the panel, on the shared field of its name.
/// The field also holds other names, so the limit must leave room for all their values.
/// A click is a match on the shared field of the clicked name.
pub fn requests_c(scenario: &Scenario, assignment: &Assignment, exact: bool) -> Vec<FacetRequest> {
    let mut requests = Vec::new();
    for attribute in &scenario.panel {
        let mut filters = vec![page_match(&scenario.page)];
        for click in &scenario.filters {
            filters.push(FieldMatch {
                field: assignment.field(&click.name),
                value: shared_value(&click.name, &click.value),
            });
        }
        requests.push(FacetRequest {
            field: assignment.field(&attribute.name),
            filters,
            limit: at_least_one(scenario.distinct_pairs),
            exact,
        });
    }
    requests
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::AttrStats;
    use crate::types::ActiveFilter;
    use std::collections::HashMap;

    fn scenario(filters: Vec<ActiveFilter>) -> Scenario {
        let mut value_counts = HashMap::new();
        value_counts.insert("red".to_string(), 2);
        value_counts.insert("blue".to_string(), 1);
        Scenario {
            label: "test".to_string(),
            page: Page {
                level: 2,
                value: "Fasteners".to_string(),
            },
            page_size: 3,
            filters,
            matching: 3,
            panel: vec![AttrStats {
                name: "Color".to_string(),
                covered: 3,
                value_counts,
            }],
            distinct_pairs: 5,
        }
    }

    fn click(name: &str, value: &str) -> ActiveFilter {
        ActiveFilter {
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    #[test]
    fn design_b_sends_one_request_per_panel_attribute() {
        let requests = requests_b(&scenario(Vec::new()), false);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].field, "attr_Color");
        assert_eq!(requests[0].filters.len(), 1);
        assert_eq!(requests[0].filters[0].field, "cat_l2");
        assert_eq!(requests[0].limit, 2);
    }

    #[test]
    fn design_a_sends_one_request_with_the_page_limit() {
        let request = request_a(&scenario(Vec::new()), true);
        assert_eq!(request.field, "attrs");
        assert_eq!(request.limit, 5);
        assert!(request.exact);
    }

    #[test]
    fn a_click_filters_every_request_in_the_way_of_its_design() {
        let s = scenario(vec![click("Brand name", "Acme")]);
        let a = request_a(&s, false);
        assert_eq!(a.filters[1].field, "attrs");
        assert_eq!(a.filters[1].value, "Brand_032name=Acme");
        let b = requests_b(&s, false);
        assert_eq!(b[0].filters[1].field, "attr_Brand_032name");
        assert_eq!(b[0].filters[1].value, "Acme");
    }

    fn assignment_for(scenario: &Scenario) -> Assignment {
        let products = vec![crate::types::Product {
            asin: String::new(),
            attributes: vec![
                ("Color".to_string(), "red".to_string()),
                ("Brand name".to_string(), "Acme".to_string()),
            ],
            categories: vec![scenario.page.value.clone()],
        }];
        crate::shared_fields::assign_fields(&products)
    }

    #[test]
    fn design_c_sends_one_request_per_panel_attribute_on_its_shared_field() {
        let s = scenario(vec![click("Brand name", "Acme")]);
        let assignment = assignment_for(&s);
        let requests = requests_c(&s, &assignment, false);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].field, assignment.field("Color"));
        assert!(requests[0].field.starts_with("facet_"));
        assert_eq!(requests[0].limit, 5);
        assert_eq!(requests[0].filters[0].field, "cat_l2");
        assert_eq!(requests[0].filters[1].field, assignment.field("Brand name"));
        assert_eq!(requests[0].filters[1].value, "Brand_032name|Acme");
    }

    #[test]
    fn the_limit_is_never_zero() {
        let mut s = scenario(Vec::new());
        s.panel[0].value_counts.clear();
        s.distinct_pairs = 0;
        assert_eq!(requests_b(&s, false)[0].limit, 1);
        assert_eq!(request_a(&s, false).limit, 1);
    }
}
