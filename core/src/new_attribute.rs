use crate::types::Product;

/// E6 adds this attribute to the catalog. It is made up, so it cannot clash with a real one.
pub const NEW_ATTRIBUTE: &str = "Eco Rating";

const VALUES: [&str; 5] = ["Grade 1", "Grade 2", "Grade 3", "Grade 4", "Grade 5"];

/// The value of the new attribute for a product. One product in six has none.
/// The value comes from the product id, so every run gives the same answer.
pub fn new_value(asin: &str) -> Option<&'static str> {
    let mut hash: u64 = 0;
    for byte in asin.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u64);
    }
    // Six slots: five values and one "no value".
    VALUES.get((hash % 6) as usize).copied()
}

/// A copy of the product with the new attribute added, if it has a value.
/// The second part tells whether the product has changed.
pub fn add_new_attribute(product: &Product) -> (Product, bool) {
    let mut copy = product.clone();
    let Some(value) = new_value(&product.asin) else {
        return (copy, false);
    };
    copy.attributes
        .push((NEW_ATTRIBUTE.to_string(), value.to_string()));
    (copy, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product(asin: &str) -> Product {
        Product {
            asin: asin.to_string(),
            attributes: vec![("Color".to_string(), "red".to_string())],
            categories: Vec::new(),
        }
    }

    #[test]
    fn same_product_always_gets_the_same_value() {
        assert_eq!(new_value("B000123"), new_value("B000123"));
    }

    #[test]
    fn about_five_in_six_products_get_a_value() {
        let mut with_value = 0;
        for number in 0..6000 {
            if new_value(&format!("B{number:07}")).is_some() {
                with_value += 1;
            }
        }
        assert!(with_value > 4500 && with_value < 5500, "{with_value}");
    }

    #[test]
    fn new_attribute_is_added_only_when_there_is_a_value() {
        for number in 0..50 {
            let asin = format!("B{number:07}");
            let (updated, changed) = add_new_attribute(&product(&asin));
            let expected = if changed { 2 } else { 1 };
            assert_eq!(updated.attributes.len(), expected);
            assert_eq!(changed, new_value(&asin).is_some());
        }
    }
}
