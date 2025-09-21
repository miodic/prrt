#![allow(dead_code)]

pub mod decoder;
pub mod encoder;
mod matrix;

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use rand::{Rng, seq::SliceRandom, thread_rng};
    use rayon::iter::{IntoParallelIterator, ParallelIterator};

    /// The systematic vandermonde code is not MDS.
    /// There is a ~ 0.5%=1/200 chance for the decoding to fail.  
    ///
    /// This is why we use cauchy matrices, where the MDS property holds for systematic matrices.
    /// see test_encode_decode_erasure_reconstruction_full_shuffle for a full-range test.
    ///
    /// This test runs through 10_485_760 matrices.
    #[test]
    fn test_encode_decode_erasure_patterns() {
        let runs = AtomicUsize::new(0);
        let failures = AtomicUsize::new(0);
        let n = 20;
        (0..(2usize.pow(n) - 1))
            .into_par_iter()
            .for_each(|erasure_positions| {
                //let mut rng = thread_rng();

                let erasures = erasure_positions.count_ones();
                for k in 1..=n - erasures {
                    let mut encoder = encoder::BlockEncoder::new(0);

                    let mut src: Vec<Vec<u8>> = vec![];
                    for _ in 0..k {
                        src.push((0..16).map(|_| rand::thread_rng().r#gen()).collect());
                    }
                    for packet in src.iter() {
                        encoder.push(packet.clone());
                    }
                    let mut shards = encoder.encode((n - k) as usize);
                    src.append(&mut shards);
                    // src holds k src packets and n-k=p shards

                    for _ in 0..1 {
                        let mut enumerated_src: Vec<(usize, Vec<u8>)> =
                            src.clone().into_iter().enumerate().collect();

                        //enumerated_src.shuffle(&mut rng);

                        let mut decoder = decoder::BlockDecoder::new(k as usize);
                        for bit in 0..n {
                            if (erasure_positions & (1 << bit)) == 0 {
                                decoder.insert(
                                    enumerated_src[bit as usize].0,
                                    enumerated_src[bit as usize].1.clone(),
                                );
                            }
                        }
                        match decoder.decode() {
                            Ok(decoded_packets) => {
                                for i in 0..k {
                                    assert_eq!(
                                        src[i as usize], decoded_packets[i as usize],
                                        "decoded packets dont match with decoder",
                                    );
                                }
                            }
                            Err(_) => {
                                failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                        };
                        runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        println!(
            "runs={}, fails={}",
            runs.load(std::sync::atomic::Ordering::Relaxed),
            failures.load(std::sync::atomic::Ordering::Relaxed)
        );
        // !!!!
        assert_eq!(failures.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    /// MDS code test
    /// We reconsturct the source packets from the vandermonde matrix only, ignoring the systematic part.
    /// This test runs through 80_645 matrices.
    #[test]
    fn test_encode_decode_erasure_reconstruction_parity_only() {
        let runs = AtomicUsize::new(0);
        let failures = AtomicUsize::new(0);
        for k in 1..=255 {
            for p in k..255 - k {
                (0..5).into_par_iter().for_each(|_| {
                    let mut rng: rand::prelude::ThreadRng = thread_rng();

                    let mut encoder = encoder::BlockEncoder::new(0);

                    let mut src: Vec<Vec<u8>> = vec![];
                    for _ in 0..k {
                        // packet length is 8
                        src.push((0..8).map(|_| rng.r#gen()).collect());
                    }
                    for packet in src.iter() {
                        encoder.push(packet.clone());
                    }
                    let shards = encoder.encode(p as usize);

                    let mut enumerated_shards: Vec<(usize, Vec<u8>)> = shards
                        .clone()
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| (i + k, v))
                        .collect();

                    enumerated_shards.shuffle(&mut rng);
                    // src holds k src packets and n-k=p shards

                    let mut enumerated_src: Vec<(usize, Vec<u8>)> =
                        src.clone().into_iter().enumerate().collect();
                    enumerated_src.append(&mut enumerated_shards);

                    let mut decoder = decoder::BlockDecoder::new(k as usize);
                    for i in 0..k {
                        decoder.insert(enumerated_src[k + i].0, enumerated_src[k + i].1.clone());
                    }

                    match decoder.decode() {
                        Ok(decoded_packets) => {
                            for i in 0..k {
                                assert_eq!(
                                    src[i as usize], decoded_packets[i as usize],
                                    "decoded packets dont match with decoder",
                                );
                            }
                        }
                        Err(_) => {
                            failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    };
                    runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                });
            }
        }
        println!(
            "runs={}, fails={}",
            runs.load(std::sync::atomic::Ordering::Relaxed),
            failures.load(std::sync::atomic::Ordering::Relaxed)
        );
        assert_eq!(failures.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    /// We test with random shuffle that includes the systematic part.
    /// If this test passes, it suggests that the code works with systematic generator matrices.
    /// This test runs through 323_850 matrices.
    #[test]
    fn test_encode_decode_erasure_reconstruction_full_shuffle() {
        let runs = AtomicUsize::new(0);
        let failures = AtomicUsize::new(0);
        for k in 1..=255 {
            (0..255 - k).into_par_iter().for_each(|p| {
                let mut rng: rand::prelude::ThreadRng = thread_rng();
                for _ in 0..10 {
                    let mut encoder = encoder::BlockEncoder::new(0);

                    let mut src: Vec<Vec<u8>> = vec![];
                    for _ in 0..k {
                        // packet length is 8
                        src.push((0..8).map(|_| rng.r#gen()).collect());
                    }
                    for packet in src.iter() {
                        encoder.push(packet.clone());
                    }
                    let shards = encoder.encode(p as usize);

                    let mut enumerated_shards: Vec<(usize, Vec<u8>)> = shards
                        .clone()
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| (i + k, v))
                        .collect();

                    enumerated_shards.shuffle(&mut rng);
                    // src holds k src packets and n-k=p shards

                    let mut enumerated_src: Vec<(usize, Vec<u8>)> =
                        src.clone().into_iter().enumerate().collect();
                    enumerated_src.append(&mut enumerated_shards);

                    enumerated_src.shuffle(&mut rng);
                    let mut decoder = decoder::BlockDecoder::new(k);
                    for i in 0..k {
                        decoder.insert(enumerated_src[i].0, enumerated_src[i].1.clone());
                    }

                    match decoder.decode() {
                        Ok(decoded_packets) => {
                            for i in 0..k {
                                assert_eq!(
                                    src[i as usize], decoded_packets[i as usize],
                                    "decoded packets dont match with decoder",
                                );
                            }
                        }
                        Err(_) => {
                            failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    };
                    runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
        println!(
            "runs={}, fails={}",
            runs.load(std::sync::atomic::Ordering::Relaxed),
            failures.load(std::sync::atomic::Ordering::Relaxed)
        );
        assert_eq!(failures.load(std::sync::atomic::Ordering::Relaxed), 0);
    }
}
