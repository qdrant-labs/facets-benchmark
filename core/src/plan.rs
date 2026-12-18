use crate::filters::{keep_matching, pick_filters};
use crate::pages::{ALL_BUCKETS, Bucket, SizedPage, count_pages, largest_page, pick_pages};
use crate::panel::{
    AttrStats, PANEL_SIZE, attribute_stats, distinct_pairs, panel_from, pick_panel,
    products_in_page,
};
use crate::types::{ActiveFilter, Page, Product};

/// E2 compares these panel sizes.
pub const E2_PANEL_SIZES: [usize; 3] = [5, 10, 20];
/// E3 compares these numbers of clicks.
pub const E3_FILTER_COUNTS: [usize; 3] = [0, 1, 3];

/// One thing to measure: a page, some clicks, and a panel.
pub struct Scenario {
    /// A short name for logs, for example "large", "panel 20" or "filters 3".
    pub label: String,
    pub page: Page,
    /// How many products the page has.
    pub page_size: usize,
    pub filters: Vec<ActiveFilter>,
    /// How many products are left after the filters.
    pub matching: usize,
    /// The panel attributes. Their counts are over the matching products.
    pub panel: Vec<AttrStats>,
    /// Design A returns every "name=value" of the matching products, so its limit is this number.
    pub distinct_pairs: usize,
}

/// E1: for each size bucket, up to three pages, each with its panel of 10 and no clicks.
pub fn plan_e1(products: &[Product]) -> Vec<Scenario> {
    let all_pages = count_pages(products);
    let mut plan = Vec::new();
    for bucket in ALL_BUCKETS {
        for sized in pick_pages(&all_pages, bucket) {
            let in_page = products_in_page(products, &sized.page);
            let stats = attribute_stats(&in_page);
            plan.push(Scenario {
                label: bucket.label().to_string(),
                page: sized.page,
                page_size: sized.size,
                filters: Vec::new(),
                matching: sized.size,
                panel: pick_panel(&stats, PANEL_SIZE),
                distinct_pairs: distinct_pairs(&stats),
            });
        }
    }
    plan
}

/// E2 and E3 both use the largest page of the Large bucket.
fn large_page(products: &[Product]) -> Option<SizedPage> {
    largest_page(&count_pages(products), Bucket::Large)
}

/// E2: one large page, with panels of 5, 10 and 20 attributes.
pub fn plan_e2(products: &[Product]) -> Vec<Scenario> {
    let Some(sized) = large_page(products) else {
        return Vec::new();
    };
    let in_page = products_in_page(products, &sized.page);
    let stats = attribute_stats(&in_page);
    let mut plan = Vec::new();
    for size in E2_PANEL_SIZES {
        plan.push(Scenario {
            label: format!("panel {size}"),
            page: sized.page.clone(),
            page_size: sized.size,
            filters: Vec::new(),
            matching: sized.size,
            panel: pick_panel(&stats, size),
            distinct_pairs: distinct_pairs(&stats),
        });
    }
    plan
}

/// E3: one large page and a panel of 10, with 0, 1 and 3 clicks.
pub fn plan_e3(products: &[Product]) -> Vec<Scenario> {
    let Some(sized) = large_page(products) else {
        return Vec::new();
    };
    let in_page = products_in_page(products, &sized.page);
    let panel = pick_panel(&attribute_stats(&in_page), PANEL_SIZE);
    let mut plan = Vec::new();
    for count in E3_FILTER_COUNTS {
        let filters = pick_filters(&in_page, &panel, count);
        let matching = keep_matching(&in_page, &filters);
        let stats = attribute_stats(&matching);
        plan.push(Scenario {
            label: format!("filters {count}"),
            page: sized.page.clone(),
            page_size: sized.size,
            filters,
            matching: matching.len(),
            panel: panel_from(&stats, &panel),
            distinct_pairs: distinct_pairs(&stats),
        });
    }
    plan
}

/// Every scenario of E1, E2 and E3. The loader uses it to know which fields to index.
pub fn all_scenarios(products: &[Product]) -> Vec<Scenario> {
    let mut all = plan_e1(products);
    all.extend(plan_e2(products));
    all.extend(plan_e3(products));
    all
}

/// The attribute names design B must index: every name used by any panel, once, sorted.
pub fn indexed_attribute_names(scenarios: &[Scenario]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for scenario in scenarios {
        for attribute in &scenario.panel {
            if !names.contains(&attribute.name) {
                names.push(attribute.name.clone());
            }
        }
    }
    names.sort();
    names
}
