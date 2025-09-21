pub const GF8_POLY: u8 = 0x1D; // x^8 = x^4 + x^3 + x^2 + 1
pub const GF16_POLY: u16 = 0x100B; // x^16 = x^12 + x^3 + x + 1
pub static GF8_EXP_TABLE: [u8; 256] = generate_exp_table_u8();
pub static GF8_LOG_TABLE: [u8; 256] = generate_log_table_u8();

pub static GF8_MUL_TABLE: [[u8; 256]; 256] = generate_mul_table();
pub static GF8_DIV_TABLE: [[u8; 256]; 256] = generate_div_table();
pub static GF16_EXP_TABLE: [u16; 65536] = generate_exp_table_u16();
pub static GF16_LOG_TABLE: [u16; 65536] = generate_log_table_u16();

const fn generate_exp_table_u8() -> [u8; 256] {
    let mut res = [0u8; 256];

    res[0] = 1; // a^0 = 1

    let mut i = 1;
    while i < u8::MAX as usize {
        let prev = res[i - 1];
        if prev & 1 << (u8::BITS - 1) != 0 {
            // MSB is set -> it will overflow
            res[i] = (prev << 1) ^ GF8_POLY;
        } else {
            res[i] = prev << 1;
        }

        i += 1;
    }
    res[255] = 1;
    res
}

const fn generate_exp_table_u16() -> [u16; 65536] {
    let mut res: [u16; 65536] = [0u16; 65536];

    res[0] = 1; // a^0 = 1

    let mut i = 1;
    while i < u16::MAX as usize {
        let prev = res[i - 1];
        if prev & 1 << (u16::BITS - 1) != 0 {
            // MSB is set -> it will overflow
            res[i] = (prev << 1) ^ GF16_POLY;
        } else {
            res[i] = prev << 1;
        }

        i += 1;
    }

    res
}

const fn generate_log_table_u8() -> [u8; 256] {
    let mut res = [0u8; 256];
    res[0] = u8::MAX;

    let mut i = 1;
    while i < u8::MAX as usize {
        let j = GF8_EXP_TABLE[i];
        res[j as usize] = i as u8;
        i += 1;
    }

    res
}

const fn generate_log_table_u16() -> [u16; 65536] {
    let mut res: [u16; 65536] = [0u16; 65536];
    res[0] = u16::MAX;

    let mut i = 1;
    while i < u16::MAX as usize {
        let j = GF16_EXP_TABLE[i];
        res[j as usize] = i as u16;
        i += 1;
    }

    res
}

const fn generate_mul_table() -> [[u8; 256]; 256] {
    const fn gf_mul(a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            return 0;
        }
        GF8_EXP_TABLE
            [(GF8_LOG_TABLE[a as usize] as usize + GF8_LOG_TABLE[b as usize] as usize) % 0xFF]
    }

    let mut res = [[0; 256]; 256];
    let mut i = 0;
    while i < 256 {
        let mut j = 0;
        while j < 256 {
            res[i][j] = gf_mul(i as u8, j as u8);
            j += 1;
        }
        i += 1;
    }
    res
}

const fn generate_div_table() -> [[u8; 256]; 256] {
    const fn gf_div(a: u8, b: u8) -> u8 {
        // this is fishy, when b is 0 it should error.
        if a == 0 || b == 0 {
            return 0;
        }

        let mut a_div_b = (GF8_LOG_TABLE[a as usize] as i16) - (GF8_LOG_TABLE[b as usize] as i16);

        if a_div_b < 0 {
            a_div_b += 255;
        }

        GF8_EXP_TABLE[(a_div_b) as usize]
    }

    let mut res = [[0; 256]; 256];
    let mut i = 0;
    while i < 256 {
        let mut j = 0;
        while j < 256 {
            res[i][j] = gf_div(i as u8, j as u8);
            j += 1;
        }
        i += 1;
    }
    res
}
