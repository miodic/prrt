#[cfg(test)]
mod gf8_tests {
    use g2p::g2p;
    use gf::{self, gf8_add, gf8_div, gf8_exp, gf8_mul, gf8_sub};
    use rayon::prelude::*;

    g2p!(GF256, 8, modulus: 0x11D);

    fn test_gf8_pairs<F>(assertion: F)
    where
        F: Fn(u8, u8) + Send + Sync,
    {
        (0..=u8::MAX).into_par_iter().for_each(|a| {
            (0..=u8::MAX).for_each(|b| {
                assertion(a, b);
            });
        });
    }

    #[test]
    fn test_mul_full() {
        test_gf8_pairs(|a, b| {
            let gfa: GF256 = a.into();
            let gfb: GF256 = b.into();

            let expected: GF256 = gfa * gfb;
            let result: u8 = gf8_mul(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}*{b}={expected}, was {result}"
            );
        });
    }

    #[test]
    fn test_div_full() {
        test_gf8_pairs(|a, b| {
            let gfa: GF256 = a.into();
            let gfb: GF256 = b.into();

            // ignore divisor 0.
            if gfb == 0.into() {
                return;
            }

            let expected: GF256 = if b != 0 { gfa / gfb } else { 0.into() };
            let result: u8 = gf8_div(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}/{b}={expected}, was {result}"
            );
        });
    }
    #[test]
    fn test_add_full() {
        test_gf8_pairs(|a, b| {
            let gfa: GF256 = a.into();
            let gfb: GF256 = b.into();

            let expected: GF256 = gfa + gfb;
            let result: u8 = gf8_add(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}+{b}={expected}, was {result}"
            );
        });
    }
    #[test]
    fn test_sub_full() {
        test_gf8_pairs(|a, b| {
            let gfa: GF256 = a.into();
            let gfb: GF256 = b.into();

            let expected: GF256 = gfa - gfb;
            let result: u8 = gf8_sub(a, b);

            assert_eq!(
                result,
                expected.into(),
                "Expected {a}-{b}={expected}, was {result}"
            );
        });
    }

    #[test]
    fn test_mul_custom() {
        assert_eq!(gf8_mul(0, 1), 0);
        assert_eq!(gf8_mul(1, 0), 0);
        assert_eq!(gf8_exp(0), 1);
        assert_eq!(gf8_exp(1), 2);
        assert_eq!(gf8_exp(2), 4);
        assert_eq!(gf8_exp(3), 8);
        assert_eq!(gf8_exp(4), 16);
        assert_eq!(gf8_exp(5), 32);
        assert_eq!(gf8_exp(255), gf8_exp(0), "exp 255,0");
    }
}
