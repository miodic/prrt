# Galois Field Library

Supports GF(2^8) and GF(2^16) operations
- sub
- add
- mul
- div
- TODO: vectorized operations

## GF(2^8)
Implemented mul and div with lookup tables. each table is 64KiB.

Computation is a single lookup.

## GF(2^16)
Implemented using LOG and EXP tables, each table is 128KiB.

both mul and div reqire 3 lookups and low-overhead operations.


## Benchmarks
Use criterion to compare against g2p crate.

```bash
cargo bench
```

## Tests
Compares gf against g2p crate and uses parallelization to speed up the tests.

```bash
cargo test
```

### GF(2^8)
Tests entire gf(2^8) mul and div tables and addition/substraction.

### GF(2^16)
Tests a subset of the space (65536 x 65536 = 4Gi).
- grid including 0 and max values
- diagonals
- random ~0.01% coverage of the entire space

## Divide by 0
This implementation defines the result of a / 0 as 0. We might want to change this to either returning a `Result` or some other form of error. If performance is critical, we can create a flag that ignores the 0 divisor and returns undefined values in this case.