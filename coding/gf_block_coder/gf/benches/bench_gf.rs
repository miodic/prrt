use criterion::BatchSize;
use criterion::{Criterion, criterion_group, criterion_main};

use rand::Rng;

use gf::{self, gf8_div, gf8_mul, gf16_div, gf16_mul};

use g2p::g2p;

g2p!(GF256, 8, modulus: 0x11D);
g2p!(GF65536, 16, modulus: 0x1100B);

fn gf16_div_alt(a: GF65536, b: GF65536) -> GF65536 {
    a / b
}
fn gf16_mul_alt(a: GF65536, b: GF65536) -> GF65536 {
    a * b
}
fn gf8_div_alt(a: GF256, b: GF256) -> GF256 {
    a / b
}
fn gf8_mul_alt(a: GF256, b: GF256) -> GF256 {
    a * b
}

fn bench_gf8_multiplication(c: &mut Criterion) {
    let mut group = c.benchmark_group("GF8 Multiplication");
    let mut rng = rand::thread_rng();

    group.bench_function("gf", |b| {
        b.iter_batched(
            || (rng.r#gen::<u8>(), rng.r#gen::<u8>()),
            |(a, b)| gf8_mul(a, b),
            BatchSize::SmallInput,
        )
    });

    group.bench_function("g2p", |b| {
        b.iter_batched(
            || (GF256(rng.r#gen::<u8>()), GF256(rng.r#gen::<u8>())),
            |(a, b)| gf8_mul_alt(a, b),
            BatchSize::SmallInput,
        )
    });

    group.finish();
}

fn bench_gf8_division(c: &mut Criterion) {
    let mut group = c.benchmark_group("GF8 Division");
    let mut rng = rand::thread_rng();

    group.bench_function("gf", |b| {
        b.iter_batched(
            || (rng.r#gen::<u8>(), rng.gen_range(1..=u8::MAX)),
            |(a, b)| gf8_div(a, b),
            BatchSize::SmallInput,
        )
    });

    group.bench_function("g2p", |b| {
        b.iter_batched(
            || (GF256(rng.r#gen::<u8>()), GF256(rng.gen_range(1..=u8::MAX))),
            |(a, b)| gf8_div_alt(a, b),
            BatchSize::SmallInput,
        )
    });

    group.finish();
}

fn bench_gf16_multiplication(c: &mut Criterion) {
    let mut group = c.benchmark_group("GF16 Multiplication");
    let mut rng = rand::thread_rng();

    group.bench_function("gf", |b| {
        b.iter_batched(
            || (rng.r#gen::<u16>(), rng.r#gen::<u16>()),
            |(a, b)| gf16_mul(a, b),
            BatchSize::SmallInput,
        )
    });

    group.bench_function("g2p", |b| {
        b.iter_batched(
            || (GF65536(rng.r#gen::<u16>()), GF65536(rng.r#gen::<u16>())),
            |(a, b)| gf16_mul_alt(a, b),
            BatchSize::SmallInput,
        )
    });

    group.finish();
}

fn bench_gf16_division(c: &mut Criterion) {
    let mut group = c.benchmark_group("GF16 Division");
    let mut rng = rand::thread_rng();

    group.bench_function("gf", |b| {
        b.iter_batched(
            || (rng.r#gen::<u16>(), rng.gen_range(1..=u16::MAX)),
            |(a, b)| gf16_div(a, b),
            BatchSize::SmallInput,
        )
    });

    group.bench_function("g2p", |b| {
        b.iter_batched(
            || {
                (
                    GF65536(rng.r#gen::<u16>()),
                    GF65536(rng.gen_range(1..=u16::MAX)),
                )
            },
            |(a, b)| gf16_div_alt(a, b),
            BatchSize::SmallInput,
        )
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_gf16_division,
    bench_gf16_multiplication,
    bench_gf8_division,
    bench_gf8_multiplication
);
criterion_main!(benches);
