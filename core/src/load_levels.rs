/// E4 runs this many shoppers at the same time, one level after the other.
pub const E4_LEVELS: [usize; 6] = [1, 2, 4, 8, 16, 32];

/// Latency counts as "still fine" while the p95 stays within this many times the p95 of one shopper.
pub const E4_LATENCY_FACTOR: u64 = 2;

/// The highest level that is still fine, given (shoppers, p95 latency) in rising order of shoppers.
/// Stops at the first level that is too slow. Returns None if the list is empty.
pub fn highest_fine_level(levels: &[(usize, u64)]) -> Option<usize> {
    let baseline = levels.first()?.1;
    let mut best = levels.first()?.0;
    for (shoppers, p95) in levels {
        if *p95 > baseline * E4_LATENCY_FACTOR {
            break;
        }
        best = *shoppers;
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_the_first_slow_level() {
        let levels = [(1, 100), (2, 150), (4, 190), (8, 400), (16, 150)];
        assert_eq!(highest_fine_level(&levels), Some(4));
    }

    #[test]
    fn all_fine_gives_the_last_level() {
        let levels = [(1, 100), (2, 120)];
        assert_eq!(highest_fine_level(&levels), Some(2));
    }

    #[test]
    fn empty_gives_none() {
        assert_eq!(highest_fine_level(&[]), None);
    }
}
