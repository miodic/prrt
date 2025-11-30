mod util;

use util::*;

#[inline(always)]
pub fn gf8_add(a: u8, b: u8) -> u8 {
    a ^ b
}
#[inline(always)]
pub fn gf8_sub(a: u8, b: u8) -> u8 {
    a ^ b
}
#[inline(always)]
pub fn gf16_add(a: u16, b: u16) -> u16 {
    a ^ b
}
#[inline(always)]
pub fn gf16_sub(a: u16, b: u16) -> u16 {
    a ^ b
}

#[inline(always)]
pub fn gf8_exp(j: u8) -> u8 {
    GF8_EXP_TABLE[j as usize]
}
#[inline(always)]
pub fn gf8_log(a: u8) -> u8 {
    GF8_LOG_TABLE[a as usize]
}
#[inline(always)]
pub fn gf16_exp(a: u16) -> u16 {
    GF16_EXP_TABLE[a as usize]
}
#[inline(always)]
pub fn gf16_log(a: u16) -> u16 {
    GF16_LOG_TABLE[a as usize]
}

/// Table based multiplication of GF(2^8) field values
#[inline(always)]
pub fn gf8_mul(a: u8, b: u8) -> u8 {
    GF8_MUL_TABLE[a as usize][b as usize]
}
/// Table based multiplication of GF(2^16) field values
#[inline(always)]
pub const fn gf16_mul(a: u16, b: u16) -> u16 {
    if a == 0 || b == 0 {
        return 0;
    }
    GF16_EXP_TABLE
        [(GF16_LOG_TABLE[a as usize] as usize + GF16_LOG_TABLE[b as usize] as usize) % 0xFFFF]
}

/// Table based dibision of GF(2^8) field values
///
/// b should not be 0
#[inline(always)]
pub fn gf8_div(a: u8, b: u8) -> u8 {
    debug_assert_ne!(b, 0);
    GF8_DIV_TABLE[a as usize][b as usize]
}

/// Table based dibision of GF(2^16) field values
///
/// returns 0 if b is 0 instead of raising an error.
#[inline]
pub const fn gf16_div(a: u16, b: u16) -> u16 {
    // TODO: this is fishy, if b==0 -> panic? return Result "div by 0"?
    if a == 0 || b == 0 {
        return 0;
    }

    // sub exponents
    let mut a_div_b = (GF16_LOG_TABLE[a as usize] as i32) - (GF16_LOG_TABLE[b as usize] as i32);

    if a_div_b < 0 {
        a_div_b += 0xFFFF;
    }

    GF16_EXP_TABLE[a_div_b as usize]
}

/// Performs a[i] *= b[i]
pub fn gf8_mul_vec(a: &mut [u8], b: &[u8]) {
    a.iter_mut().zip(b).for_each(|(av, bv)| {
        *av = gf8_mul(*av, *bv);
    });
}
/// Performs a[i] *= b[i]
pub fn gf16_mul_vec(a: &mut [u16], b: &[u16]) {
    a.iter_mut().zip(b).for_each(|(av, bv)| {
        *av = gf16_mul(*av, *bv);
    });
}
/// Performs a[i] /= b[i]
pub fn gf8_div_vec(a: &mut [u8], b: &[u8]) {
    a.iter_mut().zip(b).for_each(|(av, bv)| {
        *av = gf8_div(*av, *bv);
    });
}
/// Performs a[i] /= b[i]
pub fn gf16_div_vec(a: &mut [u16], b: &[u16]) {
    a.iter_mut().zip(b).for_each(|(av, bv)| {
        *av = gf16_div(*av, *bv);
    });
}
