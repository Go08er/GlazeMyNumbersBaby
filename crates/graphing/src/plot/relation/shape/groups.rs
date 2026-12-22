//! Things put into groups, two groups at a time.

/// Each thing starts as a group of its own. A group is named by its lowest
/// member, whatever the order of the joins.
pub(super) struct Groups(Vec<u32>);

impl Groups {
    pub(super) fn new(len: usize) -> Groups {
        Groups((0..len as u32).collect())
    }

    /// The group `i` is in.
    pub(super) fn of(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            let up = self.0[i as usize];
            self.0[i as usize] = self.0[up as usize];
            i = up;
        }
        i
    }

    /// Joins the groups of `a` and `b`. False if they were one already.
    pub(super) fn join(&mut self, a: u32, b: u32) -> bool {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b) as usize] = a.min(b);
        a != b
    }
}
