/// A fixed-size ring of the most recent samples.
pub struct History<const N: usize> {
    data: [f32; N],
    head: usize,
    len: usize,
}

impl<const N: usize> History<N> {
    pub const CAPACITY: usize = N;

    pub const fn new() -> History<N> {
        History { data: [0.0; N], head: 0, len: 0 }
    }

    pub fn push(&mut self, value: f32) {
        self.data[self.head] = value;
        self.head = (self.head + 1) % N;
        if self.len < N {
            self.len += 1;
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    /// Index 0 is the oldest retained sample, `len() - 1` the newest.
    pub fn get(&self, i: usize) -> f32 {
        self.data[(self.head + N - self.len + i) % N]
    }
}

/// Three minutes at one sample per second.
pub type UsageHistory = History<180>;

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn keeps_the_newest_samples_in_order() {
        let mut h = History::<3>::new();
        assert_eq!(h.len(), 0);
        h.push(1.0);
        h.push(2.0);
        assert_eq!((h.len(), h.get(0), h.get(1)), (2, 1.0, 2.0));
        h.push(3.0);
        h.push(4.0);
        assert_eq!((h.len(), h.get(0), h.get(1), h.get(2)), (3, 2.0, 3.0, 4.0));
    }
}
