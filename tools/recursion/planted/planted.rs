//! What recursion.py must find ("bad…", and as what may call itself if the
//! name says so) and must not ("good…").

pub fn bad_direct(n: u32) -> u32 {
    if n == 0 { 0 } else { bad_direct(n - 1) + 1 }
}

pub fn bad_even(n: u32) -> bool {
    n == 0 || bad_odd(n - 1)
}
pub fn bad_odd(n: u32) -> bool {
    n != 0 && bad_even(n - 1)
}

/// A name for others, as a theme's module has.
#[unsafe(no_mangle)]
pub extern "C" fn bad_exported(n: u32) -> u32 {
    if n == 0 { 0 } else { bad_exported(n - 1) }
}

/// Through a library's function, which calls the closure.
pub fn bad_closure(n: &[Vec<u32>]) -> usize {
    n.iter()
        .map(|v| bad_closure(&n[..v.len().min(n.len() - 1)]))
        .sum()
}

fn bad_generic<T: Copy>(v: &[T], f: &impl Fn(T)) {
    if let Some((first, rest)) = v.split_first() {
        f(*first);
        bad_generic(rest, f);
    }
}
pub fn good_user_of_it(v: &[u8]) {
    bad_generic(v, &|_| {});
}

/// Copying, comparing and dropping it does the same to what is in it.
#[derive(Clone, PartialEq)]
pub enum BadTree {
    Leaf,
    Node(Box<BadTree>, Box<BadTree>),
}
pub fn good_copy(t: &BadTree) -> (BadTree, bool) {
    (t.clone(), t == &BadTree::Leaf)
}

/// Nothing is done with it but to drop it.
pub struct BadList<T>(pub T, pub Option<Box<BadList<T>>>);
pub fn good_drop(_: BadList<u32>) {}

/// Its Debug calls itself, though nothing here calls Debug.
#[derive(Debug)]
pub enum BadUnused {
    One,
    Of(&'static BadUnused),
}

/// It only makes a closure that calls it: whether that is recursion is for a
/// person to say (a timer that starts the next one isn't).
pub struct Later(pub Box<dyn FnOnce() -> Later>);
pub fn bad_may_held(n: u32) -> Later {
    Later(Box::new(move || bad_may_held(n + 1)))
}

pub fn good_loop(mut n: u32) -> u32 {
    let mut sum = 0;
    while n > 0 {
        (sum, n) = (sum + n, n - 1);
    }
    sum
}

/// Another type's method of the same name.
pub struct GoodOuter(pub GoodInner);
pub struct GoodInner(pub Vec<u8>);
impl GoodInner {
    pub fn good_len(&self) -> usize {
        self.0.len()
    }
}
impl GoodOuter {
    pub fn good_len(&self) -> usize {
        self.0.good_len()
    }
}

/// A list of its own in place of the calls.
pub fn good_walk(t: &[Vec<usize>]) -> usize {
    let (mut todo, mut seen) = (vec![0], 0);
    while let Some(n) = todo.pop() {
        seen += 1;
        todo.extend(t.get(n).into_iter().flatten().copied().filter(|m| *m > n));
    }
    seen
}

/// So a timer does it: a library's function takes the closure and holds it.
pub fn bad_may_timer(n: u32) {
    let _ = std::thread::Builder::new().spawn(move || bad_may_timer(n + 1));
}

/// Two on one line.
#[rustfmt::skip]
pub fn bad_line_one(n: u32) -> u32 { bad_line_one(n + 1) } pub fn bad_line_two(n: u32) -> u32 { bad_line_two(n + 1) }

/// GTK's macro registers a type like this: it only tells GTK its functions.
pub struct GoodWidget;
impl GoodWidget {
    pub fn register_type() {
        std::hint::black_box(GoodWidget::good_draw as fn());
    }
    pub fn good_draw() {
        GoodWidget::register_type();
    }
}
