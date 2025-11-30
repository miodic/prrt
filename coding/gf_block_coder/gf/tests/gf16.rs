#[cfg(test)]
mod gf16_tests {
    use g2p::g2p;
    use gf::{self, gf16_add, gf16_div, gf16_mul, gf16_sub};
    use rand::{Rng, SeedableRng, rngs::StdRng};
    use rayon::prelude::*;

    g2p!(GF65536, 16, modulus: 0x1100B);

    fn test_gf16_pairs_sparse<F>(assertion: F)
    where
        F: Fn(u16, u16) + Send + Sync,
    {
        // grid
        let grid = vec![
            0, 1, 0x1111, 0x2222, 0x3333, 0x4444, 0x5555, 0x6666, 0x7777, 0x8888, 0x9999, 0xAAAA,
            0xBBBB, 0xCCCC, 0xDDDD, 0xEEEE, 0xFFFE, 0xFFFF,
        ];
        grid.into_par_iter().for_each(|a| {
            (0..=u16::MAX).for_each(|b| {
                assertion(a, b);
                assertion(b, a);
            });
        });

        // random seed
        const RAND_TEST_COUNT: u64 = 65536 * 65536 / 100 / 100 / 2; // 214k ~ 2*0.005% = 0.01%
        (0..RAND_TEST_COUNT).into_par_iter().for_each(|seed| {
            let mut rng = StdRng::seed_from_u64(seed);
            let a = rng.r#gen::<u16>();
            let b = rng.r#gen::<u16>();
            assertion(a, b);
            assertion(b, a);
        });

        // diagonal
        (0..=u16::MAX).into_par_iter().for_each(|i| {
            assertion(i, i);
            assertion(i, u16::MAX - i);
        });
    }

    #[test]
    fn test_mul_sparse() {
        test_gf16_pairs_sparse(|a, b| {
            let gfa: GF65536 = a.into();
            let gfb: GF65536 = b.into();

            let expected: GF65536 = gfa * gfb;
            let result: u16 = gf16_mul(a, b);
            assert_eq!(
                result,
                expected.into(),
                "Expected {a}*{b}={expected}, was {result}"
            );
        });
    }

    #[test]
    fn test_div_sparse() {
        test_gf16_pairs_sparse(|a, b| {
            let gfa: GF65536 = a.into();
            let gfb: GF65536 = b.into();

            let expected: GF65536 = if b != 0 { gfa / gfb } else { 0.into() };
            let result: u16 = gf16_div(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}/{b}={expected}, was {result}"
            );
        });
    }

    #[test]
    fn test_add_full() {
        test_gf16_pairs_sparse(|a, b| {
            let gfa: GF65536 = a.into();
            let gfb: GF65536 = b.into();

            let expected: GF65536 = gfa + gfb;
            let result: u16 = gf16_add(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}+{b}={expected}, was {result}"
            );
        });
    }

    #[test]
    fn test_sub_full() {
        test_gf16_pairs_sparse(|a, b| {
            let gfa: GF65536 = a.into();
            let gfb: GF65536 = b.into();

            let expected: GF65536 = gfa - gfb;
            let result: u16 = gf16_sub(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}-{b}={expected}, was {result}"
            );
        });
    }
}
