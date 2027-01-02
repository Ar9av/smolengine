//! Sorting, once for all. The standard library builds its sorting anew for each type and each comparison, 2 to 8 KB a time in the
//! browser. This builds it once, for the places, and puts everything there. Numbers that are sorted for each picture or tick keep
//! the one of the standard library, which is faster.

use std::cmp::Ordering;

/// Which one comes where. What is equal keeps its order.
fn places(many: usize, compare: &dyn Fn(usize, usize) -> Ordering) -> Vec<usize> {
    let mut all: Vec<usize> = (0..many).collect();
    all.sort_by(|a, b| compare(*a, *b));
    all
}

/// The same as `sort_by` of the standard library.
pub(crate) fn sort_by<T>(all: &mut [T], compare: impl Fn(&T, &T) -> Ordering) {
    let mut from = places(all.len(), &|a, b| compare(&all[a], &all[b]));
    for first in 0..all.len() {
        // Around in a circle, until the one that was here first has its place.
        let mut to = first;
        while from[to] != first {
            let next = std::mem::replace(&mut from[to], to);
            all.swap(to, next);
            to = next;
        }
        from[to] = to;
    }
}

#[test]
fn sorts_like_the_standard_library() {
    for many in [0, 1, 2, 3, 20, 21, 1000_usize] {
        let all: Vec<(usize, usize)> = (0..many).map(|i| (i * 7919 % 1009 % (many / 2 + 1), i)).collect();
        let (mut a, mut b) = (all.clone(), all);
        sort_by(&mut a, |a, b| a.0.cmp(&b.0));
        b.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(a, b);
    }
}
