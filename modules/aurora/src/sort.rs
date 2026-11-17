//! Luau's `table.sort` (VM/src/ltablib.cpp, `sort_rec` and its heap sort,
//! Luau 0.740), step for step: the same comparisons in the same order and
//! the same swaps, so that a list with ties comes out in the order Luau's
//! does (its sort isn't stable, and section 2's frost keeps the two ends of
//! a sorted list: which of two equal entries is kept is the sort's).
//!
//! `core` only, and nothing else of the crate: crates/gmnb-theme's tests
//! include this file to hold it to Luau's own sort.

/// Sorts `a` as Luau's `table.sort(a, less)` does.
pub fn sort<T>(a: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let n = a.len();
    if n > 0 {
        let n = n as i64;
        rec(a, 0, n - 1, n, less);
    }
}

fn lt<T>(a: &[T], i: i64, j: i64, less: &mut impl FnMut(&T, &T) -> bool) -> bool {
    less(&a[i as usize], &a[j as usize])
}

fn swap<T>(a: &mut [T], i: i64, j: i64) {
    a.swap(i as usize, j as usize);
}

fn sift_heap<T>(a: &mut [T], l: i64, u: i64, less: &mut impl FnMut(&T, &T) -> bool, root: i64) {
    let count = u - l + 1;
    let mut root = root;
    // Every element with two children.
    while root * 2 + 2 < count {
        let (left, right) = (root * 2 + 1, root * 2 + 2);
        let mut next = root;
        next = if lt(a, l + next, l + left, less) {
            left
        } else {
            next
        };
        next = if lt(a, l + next, l + right, less) {
            right
        } else {
            next
        };
        if next == root {
            break;
        }
        swap(a, l + root, l + next);
        root = next;
    }
    // The last, if it has one child.
    let last_left = root * 2 + 1;
    if last_left == count - 1 && lt(a, l + root, l + last_left, less) {
        swap(a, l + root, l + last_left);
    }
}

fn heap<T>(a: &mut [T], l: i64, u: i64, less: &mut impl FnMut(&T, &T) -> bool) {
    let count = u - l + 1;
    let mut i = count / 2 - 1;
    while i >= 0 {
        sift_heap(a, l, u, less, i);
        i -= 1;
    }
    let mut i = count - 1;
    while i > 0 {
        swap(a, l, l + i);
        sift_heap(a, l, l + i - 1, less, 0);
        i -= 1;
    }
}

fn rec<T>(a: &mut [T], l: i64, u: i64, limit: i64, less: &mut impl FnMut(&T, &T) -> bool) {
    let (mut l, mut u, mut limit) = (l, u, limit);
    while l < u {
        if limit == 0 {
            heap(a, l, u, less);
            return;
        }
        // a[l], a[(l+u)/2] and a[u]: a small sort, and the pivot.
        if lt(a, u, l, less) {
            swap(a, u, l);
        }
        if u - l == 1 {
            break;
        }
        let m = l + ((u - l) >> 1);
        if lt(a, m, l, less) {
            swap(a, m, l);
        } else if lt(a, u, m, less) {
            swap(a, m, u);
        }
        if u - l == 2 {
            break;
        }
        let p = u - 1;
        swap(a, m, u - 1);
        let mut i = l;
        let mut j = u - 1;
        loop {
            i += 1;
            while lt(a, i, p, less) {
                // (Luau raises "invalid order function" past the end; an
                // order that is one never gets there.)
                if i >= u {
                    return;
                }
                i += 1;
            }
            j -= 1;
            while lt(a, p, j, less) {
                if j <= l {
                    return;
                }
                j -= 1;
            }
            if j < i {
                break;
            }
            swap(a, i, j);
        }
        swap(a, p, i);
        limit = (limit >> 1) + (limit >> 2);
        if i - l < u - i {
            rec(a, l, i - 1, limit, less);
            l = i + 1;
        } else {
            rec(a, i + 1, u, limit, less);
            u = i - 1;
        }
    }
}
