//! A source particle may span a run of single-model GU generators. Share
//! the two GU random cursors only at birth. No live unit pointers are kept.
#[derive(Clone, Copy)]
struct Sequence {
    group: u32,
    next: u16,
    reverse: bool,
    cursors: [u32; 2],
}

pub(super) struct Windows {
    pending: [Option<Sequence>; 16],
    cursor: usize,
}

impl Windows {
    pub(super) const fn new() -> Self {
        Self {
            pending: [None; 16],
            cursor: 0,
        }
    }

    pub(super) fn sample(
        &mut self,
        group: u32,
        index: u16,
        count: u16,
        native: [u32; 2],
    ) -> [u32; 2] {
        if count < 2 || index >= count {
            return native;
        }
        // PEL layers are submitted consecutively. Native lists can be walked
        // in either direction. A missing neighbour must never reuse an old run.
        let slot = self
            .pending
            .iter()
            .position(|s| s.is_some_and(|p| p.group == group))
            .unwrap_or_else(|| {
                let i = self.cursor;
                self.cursor = (i + 1) % self.pending.len();
                i
            });
        let seq = self.pending[slot]
            .filter(|s| s.group == group && s.next == index)
            .unwrap_or(Sequence {
                group,
                next: index,
                reverse: index == count - 1,
                cursors: native,
            });
        let next = if seq.reverse {
            index.checked_sub(1)
        } else {
            (index + 1 < count).then_some(index + 1)
        };
        self.pending[slot] = next.map(|next| Sequence { next, ..seq });
        seq.cursors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_emissions_and_interleaved_tracks() {
        let mut w = Windows::new();
        assert_eq!(w.sample(0, 0, 3, [7, 8]), [7, 8]);
        assert_eq!(w.sample(1, 1, 2, [9, 10]), [9, 10]);
        assert_eq!(w.sample(0, 1, 3, [3, 3]), [7, 8]);
        assert_eq!(w.sample(1, 0, 2, [4, 5]), [9, 10]);
        assert_eq!(w.sample(0, 2, 3, [2, 3]), [7, 8]);
        assert_eq!(w.sample(0, 0, 3, [3, 4]), [3, 4]);
        assert_eq!(w.sample(0, 2, 3, [4, 6]), [4, 6]);
        assert_eq!(w.sample(0, 1, 3, [8, 9]), [4, 6]);
    }
}
