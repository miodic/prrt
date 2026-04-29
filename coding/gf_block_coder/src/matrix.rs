pub use gf::{gf8_add, gf8_div, gf8_exp, gf8_log, gf8_mul, gf8_sub};
// TODO: Add more matrices,     ?

/// Assumes 1 <= k  
///
/// Computes column `c` with `k` rows from the following table:
///
/// | α^j | Col 0 | Col 1 | Col 2 | Col 3 | Col c |
/// |--------|-------|-------|-------|-------|-------|
/// | Row 0  | α^0  | α^0  | α^0  | α^0  | α^0  |
/// | Row 1  | α^0  | α^1  | α^2  | α^3  | α^c  |
/// | Row 2  | α^0  | α^2  | α^4  | α^6  | α^2c  |
/// | Row 3  | α^0  | α^3  | α^6  | α^9  | α^3c  |
/// | Row 4  | α^0  | α^4  | α^8  | α^12 | α^4c  |
/// | Row k  | α^0  | α^k  | α^2k  | α^3k | α^kc  |
///
/// This is decently fast, all operations (gf8_exp, gf8_mul) map to a single lookup.
///
/// TODO: we could speed this up with a precomputed table:
/// - The Encoder does not need mutable access -> const lookup (avoid copy)
/// - The Decoder needs mutable access -> copy from table. (better memory locality)
#[allow(dead_code)]
pub fn gf8_vdm_col(c: u8, k: u8) -> Vec<u8> {
    debug_assert_ne!(k, 0);
    let mut col: Vec<u8> = Vec::with_capacity(k as usize);
    // 1
    col.push(1);
    if k > 1 {
        // 2
        let base: u8 = gf8_exp(c);
        col.push(base);
        // 3+
        for r in 2..k as usize {
            col.push(gf8_mul(col[r - 1], base));
        }
    }
    col
}

/// Computes column `c` with `k` rows of a cauchy matrix.
/// https://en.wikipedia.org/wiki/Cauchy_matrix
#[allow(dead_code)]
pub fn gf8_cauchy_col(c: u8, k: u8) -> Vec<u8> {
    // k determines the n value, aka c_max
    let mut col: Vec<u8> = Vec::with_capacity(k as usize);
    let x_i = c + k;
    for y_j in 0..k {
        col.push(gf8_div(1, y_j ^ x_i));
    }
    col
}

/*** MDS VDM ***/

#[allow(clippy::needless_range_loop)]
/// Create Vandermonde matrix V(elements) where V[i][j] = elements[j]^i
/// Rows correspond to powers (0, 1, 2, ..., k-1)
/// Columns correspond to elements
pub fn gf8_vandermonde_matrix(elements: &[u8], k: usize) -> Vec<Vec<u8>> {
    let mut matrix = vec![vec![0u8; elements.len()]; k];

    for col_idx in 0..elements.len() {
        let element = elements[col_idx];
        for row_idx in 0..k {
            if row_idx == 0 {
                matrix[row_idx][col_idx] = 1; // element^0 = 1
            } else if element == 0 {
                matrix[row_idx][col_idx] = 0; // 0^i = 0 for i > 0
            } else {
                // element^row_idx = exp(row_idx * log(element))
                let exp_val = (row_idx * gf8_log(element) as usize) % 255;
                matrix[row_idx][col_idx] = gf8_exp(exp_val as u8);
            }
        }
    }
    matrix
}

/// Matrix Inversion using Gauss-Jordan elimination in GF(2^8)
#[allow(clippy::needless_range_loop)]
pub fn gf8_matrix_invert(matrix: &[Vec<u8>]) -> Option<Vec<Vec<u8>>> {
    let n = matrix.len();
    if n == 0 || matrix[0].len() != n {
        return None; // Not a square matrix
    }

    // Create augmented matrix [A | I]
    let mut aug = vec![vec![0u8; 2 * n]; n];
    for i in 0..n {
        for j in 0..n {
            aug[i][j] = matrix[i][j];
        }
        aug[i][i + n] = 1; // Identity matrix on the right
    }

    // Gauss-Jordan elimination
    for i in 0..n {
        // Find pivot
        let mut pivot_row = i;
        for k in i + 1..n {
            if aug[k][i] != 0 && aug[pivot_row][i] == 0 {
                pivot_row = k;
                break;
            }
        }

        if aug[pivot_row][i] == 0 {
            return None; // Matrix is singular
        }

        // Swap rows if needed
        if pivot_row != i {
            aug.swap(i, pivot_row);
        }

        // Make pivot 1
        let pivot = aug[i][i];
        if pivot != 1 {
            for j in 0..2 * n {
                aug[i][j] = gf8_div(aug[i][j], pivot);
            }
        }

        // Eliminate column
        for k in 0..n {
            if k != i && aug[k][i] != 0 {
                let factor = aug[k][i];
                for j in 0..2 * n {
                    aug[k][j] = gf8_sub(aug[k][j], gf8_mul(factor, aug[i][j]));
                }
            }
        }
    }

    // Extract the inverse matrix
    let mut inverse = vec![vec![0u8; n]; n];
    for i in 0..n {
        for j in 0..n {
            inverse[i][j] = aug[i][j + n];
        }
    }

    Some(inverse)
}

#[allow(clippy::needless_range_loop)]
/// Multiplies two matrices in GF(2^8)
pub fn gf8_matrix_multiply(a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let rows_a = a.len();
    let cols_a = a[0].len();
    let cols_b = b[0].len();

    debug_assert_eq!(cols_a, b.len());

    let mut result = vec![vec![0u8; cols_b]; rows_a];

    for i in 0..rows_a {
        for k in 0..cols_a {
            for j in 0..cols_b {
                result[i][j] = gf8_add(result[i][j], gf8_mul(a[i][k], b[k][j]));
            }
        }
    }

    result
}

/// Creates the systematic MDS generator matrix:
/// G = [I_k | V(a)^-1 x V(b)]
/// where 'a' has k elements and 'b' has (n-k) distinct elements
pub fn gf8_systematic_vandermonde_generator(k: usize, a: &[u8], b: &[u8]) -> Option<Vec<Vec<u8>>> {
    if a.len() != k {
        return None;
    }

    let n_minus_k = b.len();
    let n = k + n_minus_k;

    // V(a) k×k matrix
    let v_a = gf8_vandermonde_matrix(a, k);

    // V(b) k×(n-k) matrix
    let v_b = gf8_vandermonde_matrix(b, k);

    // V(a)^-1
    let v_a_inv = gf8_matrix_invert(&v_a)?;

    // V(a)^-1 x V(b)
    let parity_part = gf8_matrix_multiply(&v_a_inv, &v_b);

    // systematic generator matrix
    let mut g = vec![vec![0u8; n]; k];

    for i in 0..k {
        // Identity part
        g[i][i] = 1;
        // Parity part
        for j in 0..n_minus_k {
            g[i][k + j] = parity_part[i][j];
        }
    }

    Some(g)
}

/// Wrapper over gf8_systematic_vandermonde_generator to construct from on k,n
///
/// Paper Systematic MDS Erasure Codes Based on Vandermonde Matrices Jérôme Lacan and Jérôme Fimes
pub fn gf8_systematic_vandermonde_generator_consecutive(
    k: usize,
    n: usize,
) -> Option<Vec<Vec<u8>>> {
    if n < k {
        return None;
    }

    // Use consecutive powers: a = [1, α, α^2, ..., α^(k-1)]
    let mut a = Vec::with_capacity(k);
    for i in 0..k {
        a.push(gf8_exp(i as u8));
    }

    // Use next consecutive powers: b = [α^k, α^(k+1), ..., α^(n-1)]
    let mut b = Vec::with_capacity(n - k);
    for i in k..n {
        b.push(gf8_exp(i as u8));
    }

    gf8_systematic_vandermonde_generator(k, &a, &b)
}

pub struct SystematicVandermondeMatrix {
    matrix: Vec<Vec<u8>>,
}

impl SystematicVandermondeMatrix {
    pub fn new(k: usize, n: usize) -> Option<Self> {
        let matrix = gf8_systematic_vandermonde_generator_consecutive(k, n)?;
        Some(Self { matrix })
    }

    pub fn get_col(&self, i: usize) -> Option<Vec<u8>> {
        // Check if matrix is empty or column index is out of bounds
        if self.matrix.is_empty() || i >= self.matrix[0].len() {
            return None;
        }

        let mut col = Vec::with_capacity(self.matrix.len());
        for row in &self.matrix {
            col.push(row[i]);
        }
        Some(col)
    }
}

#[cfg(test)]
mod tests {
    use gf::gf8_exp;

    use super::*;

    #[test]
    // Example usage:
    pub fn test_systematic_vdm() {
        // Create a [7,4] systematic MDS code
        let k = 4;
        let n = 7;
        let g = gf8_systematic_vandermonde_generator_consecutive(k, n);
        assert!(g.is_some());
        println!("{:?}", g.unwrap());

        let a = gf8_vandermonde_matrix(&[1, 2, 3, 4, 5], 5);
        println!("{:?}", a);
    }

    #[test]
    fn test_vdm_col() {
        let a = gf8_exp;
        let matrix: [[u8; 19]; 19] = [
            [
                // col 0
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
                a(0),
            ],
            [
                //col 1
                a(0),
                a(1),
                a(2),
                a(3),
                a(4),
                a(5),
                a(6),
                a(7),
                a(8),
                a(9),
                a(10),
                a(11),
                a(12),
                a(13),
                a(14),
                a(15),
                a(16),
                a(17),
                a(18),
            ],
            [
                a(0),
                a(2),
                a(4),
                a(6),
                a(8),
                a(10),
                a(12),
                a(14),
                a(16),
                a(18),
                a(20),
                a(22),
                a(24),
                a(26),
                a(28),
                a(30),
                a(32),
                a(34),
                a(36),
            ],
            [
                a(0),
                a(3),
                a(6),
                a(9),
                a(12),
                a(15),
                a(18),
                a(21),
                a(24),
                a(27),
                a(30),
                a(33),
                a(36),
                a(39),
                a(42),
                a(45),
                a(48),
                a(51),
                a(54),
            ],
            [
                a(0),
                a(4),
                a(8),
                a(12),
                a(16),
                a(20),
                a(24),
                a(28),
                a(32),
                a(36),
                a(40),
                a(44),
                a(48),
                a(52),
                a(56),
                a(60),
                a(64),
                a(68),
                a(72),
            ],
            [
                a(0),
                a(5),
                a(10),
                a(15),
                a(20),
                a(25),
                a(30),
                a(35),
                a(40),
                a(45),
                a(50),
                a(55),
                a(60),
                a(65),
                a(70),
                a(75),
                a(80),
                a(85),
                a(90),
            ],
            [
                a(0),
                a(6),
                a(12),
                a(18),
                a(24),
                a(30),
                a(36),
                a(42),
                a(48),
                a(54),
                a(60),
                a(66),
                a(72),
                a(78),
                a(84),
                a(90),
                a(96),
                a(102),
                a(108),
            ],
            [
                a(0),
                a(7),
                a(14),
                a(21),
                a(28),
                a(35),
                a(42),
                a(49),
                a(56),
                a(63),
                a(70),
                a(77),
                a(84),
                a(91),
                a(98),
                a(105),
                a(112),
                a(119),
                a(126),
            ],
            [
                a(0),
                a(8),
                a(16),
                a(24),
                a(32),
                a(40),
                a(48),
                a(56),
                a(64),
                a(72),
                a(80),
                a(88),
                a(96),
                a(104),
                a(112),
                a(120),
                a(128),
                a(136),
                a(144),
            ],
            [
                a(0),
                a(9),
                a(18),
                a(27),
                a(36),
                a(45),
                a(54),
                a(63),
                a(72),
                a(81),
                a(90),
                a(99),
                a(108),
                a(117),
                a(126),
                a(135),
                a(144),
                a(153),
                a(162),
            ],
            [
                a(0),
                a(10),
                a(20),
                a(30),
                a(40),
                a(50),
                a(60),
                a(70),
                a(80),
                a(90),
                a(100),
                a(110),
                a(120),
                a(130),
                a(140),
                a(150),
                a(160),
                a(170),
                a(180),
            ],
            [
                a(0),
                a(11),
                a(22),
                a(33),
                a(44),
                a(55),
                a(66),
                a(77),
                a(88),
                a(99),
                a(110),
                a(121),
                a(132),
                a(143),
                a(154),
                a(165),
                a(176),
                a(187),
                a(198),
            ],
            [
                a(0),
                a(12),
                a(24),
                a(36),
                a(48),
                a(60),
                a(72),
                a(84),
                a(96),
                a(108),
                a(120),
                a(132),
                a(144),
                a(156),
                a(168),
                a(180),
                a(192),
                a(204),
                a(216),
            ],
            [
                a(0),
                a(13),
                a(26),
                a(39),
                a(52),
                a(65),
                a(78),
                a(91),
                a(104),
                a(117),
                a(130),
                a(143),
                a(156),
                a(169),
                a(182),
                a(195),
                a(208),
                a(221),
                a(234),
            ],
            [
                a(0),
                a(14),
                a(28),
                a(42),
                a(56),
                a(70),
                a(84),
                a(98),
                a(112),
                a(126),
                a(140),
                a(154),
                a(168),
                a(182),
                a(196),
                a(210),
                a(224),
                a(238),
                a(252),
            ],
            [
                a(0),
                a(15),
                a(30),
                a(45),
                a(60),
                a(75),
                a(90),
                a(105),
                a(120),
                a(135),
                a(150),
                a(165),
                a(180),
                a(195),
                a(210),
                a(225),
                a(240),
                a(255),
                a((270 - 255) as u8),
            ],
            [
                a(0),
                a(16),
                a(32),
                a(48),
                a(64),
                a(80),
                a(96),
                a(112),
                a(128),
                a(144),
                a(160),
                a(176),
                a(192),
                a(208),
                a(224),
                a(240),
                a((256 - 255) as u8),
                a((272 - 255) as u8),
                a((288 - 255) as u8),
            ],
            [
                a(0),
                a(17),
                a(34),
                a(51),
                a(68),
                a(85),
                a(102),
                a(119),
                a(136),
                a(153),
                a(170),
                a(187),
                a(204),
                a(221),
                a(238),
                a(255),
                a((272 - 255) as u8),
                a((289 - 255) as u8),
                a((306 - 255) as u8),
            ],
            [
                a(0),
                a(18),
                a(36),
                a(54),
                a(72),
                a(90),
                a(108),
                a(126),
                a(144),
                a(162),
                a(180),
                a(198),
                a(216),
                a(234),
                a(252),
                a((270 - 255) as u8),
                a((288 - 255) as u8),
                a((306 - 255) as u8),
                a((324 - 255) as u8),
            ],
        ];

        let matrix_raw = [
            [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
            [
                1, 2, 4, 8, 16, 32, 64, 128, 29, 58, 116, 232, 205, 135, 19, 38, 76, 152, 45,
            ],
            [
                1, 4, 16, 64, 29, 116, 205, 19, 76, 45, 180, 234, 143, 6, 24, 96, 157, 78, 37,
            ],
            [
                1, 8, 64, 58, 205, 38, 45, 117, 143, 12, 96, 39, 37, 53, 181, 193, 70, 10, 80,
            ],
            [
                1, 16, 29, 205, 76, 180, 143, 24, 157, 37, 106, 238, 70, 20, 93, 185, 95, 153, 101,
            ],
            [
                1, 32, 116, 38, 180, 3, 96, 156, 106, 193, 5, 160, 185, 190, 94, 15, 253, 214, 223,
            ],
            [
                1, 64, 205, 45, 143, 96, 37, 181, 70, 80, 185, 97, 101, 120, 107, 223, 217, 68, 208,
            ],
            [
                1, 128, 19, 117, 24, 156, 181, 140, 93, 161, 94, 60, 107, 163, 67, 26, 129, 147,
                102,
            ],
            [
                1, 29, 76, 143, 157, 106, 70, 93, 95, 101, 253, 254, 217, 13, 129, 59, 133, 79, 168,
            ],
            [
                1, 58, 45, 12, 37, 193, 80, 161, 101, 231, 223, 134, 208, 237, 102, 169, 168, 146,
                191,
            ],
            [
                1, 116, 180, 96, 106, 5, 185, 94, 253, 223, 17, 103, 59, 46, 132, 85, 230, 215, 150,
            ],
            [
                1, 232, 234, 39, 238, 160, 97, 60, 254, 134, 103, 118, 184, 84, 57, 145, 227, 220,
                7,
            ],
            [
                1, 205, 143, 37, 70, 185, 101, 107, 217, 208, 59, 184, 168, 228, 252, 150, 130,
                221, 195,
            ],
            [
                1, 135, 6, 53, 20, 190, 120, 163, 13, 237, 46, 84, 228, 229, 98, 100, 81, 69, 251,
            ],
            [
                1, 19, 24, 181, 93, 94, 107, 67, 129, 102, 132, 57, 252, 98, 200, 89, 18, 11, 173,
            ],
            [
                1, 38, 96, 193, 185, 15, 223, 26, 59, 169, 85, 145, 150, 100, 89, 36, 44, 1, 38,
            ],
            [
                1, 76, 157, 70, 95, 253, 217, 129, 133, 168, 230, 227, 130, 81, 18, 44, 2, 152, 39,
            ],
            [
                1, 152, 78, 10, 153, 214, 68, 147, 79, 146, 215, 220, 221, 69, 11, 1, 152, 78, 10,
            ],
            [
                1, 45, 37, 80, 101, 223, 208, 102, 168, 191, 150, 7, 195, 251, 173, 38, 39, 10, 47,
            ],
        ];

        for i in 0..matrix.len() {
            let c_gen = gf8_vdm_col(i as u8, 19);
            assert_eq!(c_gen, matrix[i].to_vec(), "failed col a {}", i);
            assert_eq!(c_gen, matrix_raw[i].to_vec(), "failed col raw {}", i);
        }
    }
}
