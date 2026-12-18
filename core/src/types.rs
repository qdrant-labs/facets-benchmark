/// Browse pages come from the first levels of the category tree.
pub const MAX_LEVEL: usize = 3;

#[derive(Clone)]
pub struct Product {
    pub asin: String,
    /// (name, value) pairs, for example ("Color", "green").
    pub attributes: Vec<(String, String)>,
    /// Category path, top level first.
    pub categories: Vec<String>,
}

/// A browse page: a level in the category tree plus a value at that level.
/// The level is part of the page, because one name can appear at two levels.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Page {
    pub level: usize,
    pub value: String,
}

/// A value the shopper clicked, for example Color = green.
#[derive(Clone)]
pub struct ActiveFilter {
    pub name: String,
    pub value: String,
}

impl Page {
    /// A short name for logs and result files, for example "L2:Fasteners".
    pub fn label(&self) -> String {
        format!("L{}:{}", self.level, self.value)
    }
}

impl Product {
    /// True if the product has this attribute with this value.
    pub fn has(&self, name: &str, value: &str) -> bool {
        for (n, v) in &self.attributes {
            if n == name && v == value {
                return true;
            }
        }
        false
    }

    pub fn is_in(&self, page: &Page) -> bool {
        match self.categories.get(page.level - 1) {
            Some(value) => *value == page.value,
            None => false,
        }
    }
}
