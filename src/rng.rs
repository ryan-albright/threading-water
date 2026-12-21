pub(crate) struct XorShift64 {
    pub(crate) state: u64,
}

impl XorShift64 {
    pub fn new(seed: u64) -> XorShift64 {
        Self {
            state: if seed == 0 { 0x9E3779B97F4A7C15 } else { seed },
        }
    }

    fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x.wrapping_mul(0x2545F4914F6CED1D)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        let s = self.next();
        s % n
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn below_returns_all_values() {
        let mut rng = XorShift64::new(1);
        let n = 3;

        let mut possible_values = HashSet::<u64>::new();
        for _ in 0..1000 {
            let s = rng.below(n);
            assert!(s < n);
            possible_values.insert(s);
        }

        assert_eq!(possible_values.len(), n.try_into().unwrap());
    }

    fn sequence(seed: u64, length: usize) -> Vec<u64> {
        let mut rng = XorShift64::new(seed);

        let mut results = Vec::<u64>::new();
        for _ in 0..length {
            results.push(rng.next());
        }
        results
    }

    #[test]
    fn xorshift_is_deterministic() {
        assert_eq!(sequence(1, 10), sequence(1, 10));
        assert_ne!(sequence(1, 10), sequence(2, 10));
    }
}
