use crate::types::{MAX_LEVEL, Page, Product};
use std::collections::HashMap;

/// Pages smaller than this are ignored: a panel on a handful of products means nothing.
pub const MIN_PAGE_SIZE: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bucket {
    Small,
    Medium,
    Large,
    VeryLarge,
}

pub const ALL_BUCKETS: [Bucket; 4] = [
    Bucket::Small,
    Bucket::Medium,
    Bucket::Large,
    Bucket::VeryLarge,
];

pub struct SizedPage {
    pub page: Page,
    pub size: usize,
}

impl Bucket {
    pub fn label(self) -> &'static str {
        match self {
            Bucket::Small => "small",
            Bucket::Medium => "medium",
            Bucket::Large => "large",
            Bucket::VeryLarge => "very_large",
        }
    }
}

/// None means the page is too small to use.
pub fn bucket_of(size: usize) -> Option<Bucket> {
    if size < MIN_PAGE_SIZE {
        None
    } else if size < 1_000 {
        Some(Bucket::Small)
    } else if size < 10_000 {
        Some(Bucket::Medium)
    } else if size < 100_000 {
        Some(Bucket::Large)
    } else {
        Some(Bucket::VeryLarge)
    }
}

/// Counts the products of every page. The result is sorted by size, then level, then value.
pub fn count_pages(products: &[Product]) -> Vec<SizedPage> {
    let mut counts: HashMap<Page, usize> = HashMap::new();
    for product in products {
        for level in 1..=MAX_LEVEL {
            if let Some(value) = product.categories.get(level - 1) {
                let page = Page {
                    level,
                    value: value.clone(),
                };
                *counts.entry(page).or_insert(0) += 1;
            }
        }
    }
    let mut sized: Vec<SizedPage> = Vec::new();
    for (page, size) in counts {
        sized.push(SizedPage { page, size });
    }
    sized.sort_by(|a, b| {
        (a.size, a.page.level, &a.page.value).cmp(&(b.size, b.page.level, &b.page.value))
    });
    sized
}

/// Takes the smallest, the middle and the largest page. With three pages or fewer, takes all.
pub fn spread(sorted_pages: Vec<SizedPage>) -> Vec<SizedPage> {
    let n = sorted_pages.len();
    if n <= 3 {
        return sorted_pages;
    }
    let keep = [0, n / 2, n - 1];
    let mut picked = Vec::new();
    for (index, page) in sorted_pages.into_iter().enumerate() {
        if keep.contains(&index) {
            picked.push(page);
        }
    }
    picked
}

/// The largest page of a bucket. The input must be sorted by size, as `count_pages` gives it.
pub fn largest_page(sorted_pages: &[SizedPage], bucket: Bucket) -> Option<SizedPage> {
    let mut largest = None;
    for sized in sorted_pages {
        if bucket_of(sized.size) == Some(bucket) {
            largest = Some(SizedPage {
                page: sized.page.clone(),
                size: sized.size,
            });
        }
    }
    largest
}

/// The pages of one bucket, spread out.
pub fn pick_pages(sorted_pages: &[SizedPage], bucket: Bucket) -> Vec<SizedPage> {
    let mut in_bucket = Vec::new();
    for sized in sorted_pages {
        if bucket_of(sized.size) == Some(bucket) {
            in_bucket.push(SizedPage {
                page: sized.page.clone(),
                size: sized.size,
            });
        }
    }
    spread(in_bucket)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product(path: &[&str]) -> Product {
        Product {
            asin: String::new(),
            attributes: Vec::new(),
            categories: path.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn sized(value: &str, size: usize) -> SizedPage {
        SizedPage {
            page: Page {
                level: 1,
                value: value.to_string(),
            },
            size,
        }
    }

    #[test]
    fn buckets_follow_the_size_limits() {
        assert_eq!(bucket_of(99), None);
        assert_eq!(bucket_of(100), Some(Bucket::Small));
        assert_eq!(bucket_of(999), Some(Bucket::Small));
        assert_eq!(bucket_of(1_000), Some(Bucket::Medium));
        assert_eq!(bucket_of(10_000), Some(Bucket::Large));
        assert_eq!(bucket_of(100_000), Some(Bucket::VeryLarge));
    }

    #[test]
    fn the_same_name_at_two_levels_is_two_pages() {
        let products = vec![product(&["Shoes", "Shoes"]), product(&["Shoes", "Boots"])];
        let counts = count_pages(&products);
        let level1 = counts.iter().find(|s| s.page.level == 1).unwrap();
        let level2 = counts
            .iter()
            .find(|s| s.page.level == 2 && s.page.value == "Shoes")
            .unwrap();
        assert_eq!(level1.size, 2);
        assert_eq!(level2.size, 1);
    }

    #[test]
    fn spread_takes_smallest_middle_largest() {
        let pages = vec![
            sized("a", 1),
            sized("b", 2),
            sized("c", 3),
            sized("d", 4),
            sized("e", 5),
        ];
        let picked: Vec<usize> = spread(pages).iter().map(|s| s.size).collect();
        assert_eq!(picked, vec![1, 3, 5]);
    }

    #[test]
    fn largest_page_is_the_last_one_in_the_bucket() {
        let pages = vec![sized("a", 150), sized("b", 900), sized("c", 5_000)];
        let largest = largest_page(&pages, Bucket::Small).unwrap();
        assert_eq!(largest.size, 900);
        assert!(largest_page(&pages, Bucket::VeryLarge).is_none());
    }

    #[test]
    fn spread_keeps_all_when_there_are_three_or_fewer() {
        assert_eq!(spread(vec![sized("a", 1), sized("b", 2)]).len(), 2);
    }
}
