// Written with plain comparisons on purpose: Aeneas reads these better than `contains`.
#![allow(clippy::manual_range_contains, clippy::question_mark)]

const FIELD_PREFIX: &str = "attr_";

/// Qdrant accepts only letters, digits, '-' and '_' in an indexed key.
/// '_' is left out of this list because it starts an escape.
fn is_safe(byte: u8) -> bool {
    let is_digit = byte >= b'0' && byte <= b'9';
    let is_upper = byte >= b'A' && byte <= b'Z';
    let is_lower = byte >= b'a' && byte <= b'z';
    is_digit || is_upper || is_lower || byte == b'-'
}

/// Keeps safe bytes. Any other byte becomes '_' plus its number with three digits,
/// for example ' ' (byte 32) -> "_032" and '?' (byte 63) -> "_063".
/// '_' itself is escaped too, so no two names give the same result.
///
/// This is the function we prove in Lean. It works on bytes and uses a simple loop,
/// because Aeneas reads only part of Rust.
pub fn escape_bytes(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < name.len() {
        let byte = name[i];
        if is_safe(byte) {
            out.push(byte);
        } else {
            out.push(b'_');
            out.push(b'0' + byte / 100);
            out.push(b'0' + (byte / 10) % 10);
            out.push(b'0' + byte % 10);
        }
        i += 1;
    }
    out
}

/// Text version of `escape_bytes`. The output is always plain ASCII.
pub fn escape_name(name: &str) -> String {
    String::from_utf8(escape_bytes(name.as_bytes())).unwrap()
}

/// Design B: the payload field that holds one attribute.
pub fn field_name(attribute_name: &str) -> String {
    format!("{FIELD_PREFIX}{}", escape_name(attribute_name))
}

/// Design A: one "name=value" string. Only the name is escaped, so the
/// first '=' always ends the name.
pub fn attr_tag(attribute_name: &str, value: &str) -> String {
    format!("{}={}", escape_name(attribute_name), value)
}

/// The escaped name at the start of a tag.
pub fn tag_name_part(tag: &str) -> &str {
    match tag.find('=') {
        Some(end) => &tag[..end],
        None => tag,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value of a digit byte, or None if the byte is not a digit.
    fn digit_value(byte: u8) -> Option<usize> {
        if byte >= b'0' && byte <= b'9' {
            Some((byte - b'0') as usize)
        } else {
            None
        }
    }

    /// The reverse of `escape_bytes`. Used by the tests to check the round trip.
    pub fn unescape_bytes(escaped: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < escaped.len() {
            if escaped[i] == b'_' {
                if i + 3 >= escaped.len() {
                    return None;
                }
                let hundreds = match digit_value(escaped[i + 1]) {
                    Some(value) => value,
                    None => return None,
                };
                let tens = match digit_value(escaped[i + 2]) {
                    Some(value) => value,
                    None => return None,
                };
                let units = match digit_value(escaped[i + 3]) {
                    Some(value) => value,
                    None => return None,
                };
                let number = hundreds * 100 + tens * 10 + units;
                if number > 255 {
                    return None;
                }
                out.push(number as u8);
                i += 4;
            } else {
                out.push(escaped[i]);
                i += 1;
            }
        }
        Some(out)
    }

    #[test]
    fn plain_name_gets_the_prefix() {
        assert_eq!(field_name("Color"), "attr_Color");
        assert_eq!(field_name(""), "attr_");
    }

    #[test]
    fn unsafe_characters_are_escaped() {
        assert_eq!(
            field_name("Batteries Included?"),
            "attr_Batteries_032Included_063"
        );
        assert_eq!(field_name("a.b[0]"), "attr_a_046b_0910_093");
        assert_eq!(field_name("a_b"), "attr_a_095b");
    }

    #[test]
    fn names_that_look_escaped_do_not_collide() {
        assert_ne!(field_name("a b"), field_name("a_032b"));
        assert_ne!(field_name("_"), field_name("_095"));
    }

    #[test]
    fn unescape_undoes_escape() {
        for name in [
            "",
            "Color",
            "a.b",
            "a_032b",
            "x[0]=y",
            "__",
            "naïve ü.[]",
            "日本",
        ] {
            let back = unescape_bytes(&escape_bytes(name.as_bytes())).unwrap();
            assert_eq!(back, name.as_bytes());
        }
    }

    #[test]
    fn escaped_names_only_hold_safe_characters() {
        let escaped = escape_name("naïve ü.[]=% 日本");
        assert!(
            escaped
                .bytes()
                .all(|b| is_safe(b) || b == b'_' || b.is_ascii_digit())
        );
    }

    #[test]
    fn tags_with_equal_signs_do_not_collide() {
        assert_ne!(attr_tag("a=b", "c"), attr_tag("a", "b=c"));
    }

    #[test]
    fn tag_name_part_ends_at_the_first_equal_sign() {
        assert_eq!(tag_name_part(&attr_tag("a=b", "c=d")), "a_061b");
    }
}
