// Written with plain while loops on purpose: Aeneas reads these better than iterators.
#![allow(clippy::needless_range_loop, clippy::ptr_arg, clippy::collapsible_if, clippy::collapsible_else_if, clippy::identity_op)]

//! Graph coloring with the DSATUR rule. This is the function we prove in Lean.
//!
//! The graph is a square table: `together[a][b]` is true when names `a` and `b` are in the
//! list of one path, so they must not share a field. A color is a field number.

/// The field of every name, and how many fields were used.
pub struct Coloring {
    pub colors: Vec<usize>,
    pub count: usize,
}

/// How many entries of row `r` of the table are true.
fn count_true(table: &Vec<Vec<bool>>, r: usize) -> usize {
    let mut total = 0;
    let mut i = 0;
    while i < table[r].len() {
        if table[r][i] {
            total += 1;
        }
        i += 1;
    }
    total
}

/// The lowest number whose entry in row `r` is false. The row is longer than the number of true
/// entries, so there always is one. If none is found, this gives the length of the row.
fn first_false(table: &Vec<Vec<bool>>, r: usize) -> usize {
    let mut i = 0;
    while i < table[r].len() {
        if !table[r][i] {
            return i;
        }
        i += 1;
    }
    table[r].len()
}

/// The next name to color: the one whose neighbors use the most different fields.
/// Ties go to the name with more neighbors, then to the lower number.
/// `different[a]` is how many fields the neighbors of `a` use.
fn pick_next(done: &Vec<bool>, different: &Vec<usize>, degree: &Vec<usize>) -> usize {
    let mut next = 0;
    let mut found = false;
    let mut best_different = 0;
    let mut best_degree = 0;
    let mut number = 0;
    while number < done.len() {
        if !done[number] {
            let uses = different[number];
            let d = degree[number];
            let mut better = false;
            if found {
                if uses > best_different {
                    better = true;
                } else if uses == best_different {
                    if d > best_degree {
                        better = true;
                    }
                }
            } else {
                better = true;
            }
            // The `+ 0` is on purpose. Without it Aeneas cannot find the loop fixed point
            // when a variable is a plain copy of the loop counter.
            if better {
                next = number + 0;
                found = true;
                best_different = uses + 0;
                best_degree = d + 0;
            }
        }
        number += 1;
    }
    next
}

/// Colors every name so that two names that are together get different colors.
/// The table must be square and symmetric. The result is the same every time.
pub fn color_dsatur(together: &Vec<Vec<bool>>) -> Coloring {
    let count = together.len();
    let mut degree: Vec<usize> = Vec::new();
    let mut row = 0;
    while row < count {
        degree.push(count_true(together, row));
        row += 1;
    }
    let mut colors: Vec<usize> = vec![0; count];
    let mut done: Vec<bool> = vec![false; count];
    let mut different: Vec<usize> = vec![0; count];
    // seen_around[a][f] is true when a neighbor of `a` already has field `f`.
    let mut seen_around: Vec<Vec<bool>> = vec![vec![false; count]; count];
    let mut field_count = 0;
    let mut step = 0;
    while step < count {
        let number = pick_next(&done, &different, &degree);
        let field = first_false(&seen_around, number);
        colors[number] = field;
        done[number] = true;
        if field + 1 > field_count {
            field_count = field + 1;
        }
        let mut other = 0;
        while other < count {
            if together[number][other] && field < count {
                if !seen_around[other][field] {
                    seen_around[other][field] = true;
                    different[other] += 1;
                }
            }
            other += 1;
        }
        step += 1;
    }
    Coloring {
        colors,
        count: field_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(count: usize, edges: &[(usize, usize)]) -> Vec<Vec<bool>> {
        let mut together = vec![vec![false; count]; count];
        for &(a, b) in edges {
            together[a][b] = true;
            together[b][a] = true;
        }
        together
    }

    /// The plain rule, written the slow way: recount the fields around each name every time.
    fn slow_dsatur(together: &[Vec<bool>]) -> Vec<usize> {
        let count = together.len();
        let degree: Vec<usize> = together
            .iter()
            .map(|row| row.iter().filter(|&&flag| flag).count())
            .collect();
        let mut colors: Vec<Option<usize>> = vec![None; count];
        for _ in 0..count {
            let mut next = None;
            let mut best = (0, 0);
            for a in 0..count {
                if colors[a].is_some() {
                    continue;
                }
                let mut used: Vec<usize> = (0..count)
                    .filter(|&b| together[a][b])
                    .filter_map(|b| colors[b])
                    .collect();
                used.sort();
                used.dedup();
                let score = (used.len(), degree[a]);
                if next.is_none() || score > best {
                    next = Some(a);
                    best = score;
                }
            }
            let a = next.unwrap();
            let used: Vec<usize> = (0..count)
                .filter(|&b| together[a][b])
                .filter_map(|b| colors[b])
                .collect();
            let mut field = 0;
            while used.contains(&field) {
                field += 1;
            }
            colors[a] = Some(field);
        }
        colors.into_iter().map(|c| c.unwrap()).collect()
    }

    #[test]
    fn it_gives_the_same_colors_as_the_slow_rule() {
        let mut seed: u64 = 12345;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for size in [1, 2, 5, 12, 30, 60] {
            for density in [1, 3, 6] {
                let mut together = vec![vec![false; size]; size];
                for a in 0..size {
                    for b in (a + 1)..size {
                        if next() % 10 < density {
                            together[a][b] = true;
                            together[b][a] = true;
                        }
                    }
                }
                let fast = color_dsatur(&together);
                let slow = slow_dsatur(&together);
                assert_eq!(fast.colors, slow);
                assert_eq!(fast.count, slow.iter().max().map_or(0, |m| m + 1));
            }
        }
    }

    #[test]
    fn a_triangle_needs_three_colors() {
        let result = color_dsatur(&table(3, &[(0, 1), (1, 2), (0, 2)]));
        assert_eq!(result.count, 3);
    }

    #[test]
    fn a_path_needs_two_colors() {
        let result = color_dsatur(&table(4, &[(0, 1), (1, 2), (2, 3)]));
        assert_eq!(result.count, 2);
    }

    #[test]
    fn no_edges_need_one_color() {
        assert_eq!(color_dsatur(&table(3, &[])).count, 1);
    }

    #[test]
    fn no_names_need_no_color() {
        assert_eq!(color_dsatur(&table(0, &[])).count, 0);
    }

    #[test]
    fn neighbors_get_different_colors() {
        let edges = [(0, 1), (0, 2), (1, 3), (2, 3), (3, 4), (4, 0)];
        let together = table(5, &edges);
        let result = color_dsatur(&together);
        for &(a, b) in &edges {
            assert_ne!(result.colors[a], result.colors[b]);
        }
    }
}
