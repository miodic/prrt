use crate::constants::{BINOM_MAX, MAX_N};

pub static BINOM: [[f64; BINOM_MAX]; BINOM_MAX] = {
    let mut array = [[0.0; BINOM_MAX]; BINOM_MAX];
    let mut n = 0;
    while n < BINOM_MAX {
        array[n][0] = 1.0;
        let mut k = 1;
        while k <= n {
            array[n][k] = array[n - 1][k] + array[n - 1][k - 1];
            k += 1;
        }
        n += 1;
    }
    array
};

/// Probability mass function for the binomial distribution.
/// Assumes all arguments to be compatible with N_MAX and BINOM.
/// This has complexity of O(1)
#[inline(always)]
fn pmf(j: usize, n: usize, p_e_powers: &[f64], one_minus_p_e_powers: &[f64]) -> f64 {
    // Safety check for bounds
    if n >= BINOM_MAX || j > n {
        return 0.0;
    }

    // BINOM[n][j] * P_e^j * (1-P_e)^(n-j)
    BINOM[n][j] * p_e_powers[j] * one_minus_p_e_powers[n - j]
}

/// This has complexity of O(p) = O(min(k,p))
#[inline(always)]
pub fn calc_residual_erasure_rate_large_k(
    k: u16,
    p: u16,
    p_e: f64,
    ratio: f64,
    p_e_powers: &[f64],
    one_minus_p_e_powers: &[f64],
) -> f64 {
    if p_e >= 1.0 {
        return 1.0;
    }
    if p_e == 0.0 {
        return 0.0;
    }

    let k_usize = k as usize;
    let p_usize = p as usize;
    let mut ps_p: f64 = 0.0;
    let mut plr_1: f64 = 0.0;
    let min_pk = p.min(k) as usize;

    // Part 1: plr_1 computation (already O(p) - unchanged)
    for i in 0..=min_pk {
        plr_1 += BINOM[k_usize][i] * ps_p * i as f64;
        ps_p = ratio * (BINOM[p_usize][p_usize - i] + ps_p);
    }
    plr_1 *= p_e_powers[p_usize] * one_minus_p_e_powers[k_usize];

    let mut plr_2: f64 = 0.0;
    if k >= 1 {
        // Compute CDF: sum_{m=0 to p-1} C(k-1,m) * p_e^m * (1-p_e)^(k-1-m)
        let mut cdf_sum: f64 = 0.0;
        let upper_limit = p.min(k) as usize;

        for m in 0..upper_limit {
            cdf_sum +=
                BINOM[k_usize - 1][m] * p_e_powers[m] * one_minus_p_e_powers[k_usize - 1 - m];
        }

        // plr_2 = k * p_e * (1 - cdf_sum)
        plr_2 = k as f64 * p_e * (1.0 - cdf_sum);
    }

    (plr_1 + plr_2) / (k as f64)
}

/// This has complexity of O(k) = O(min(k,p))
#[inline(always)]
pub fn calc_residual_erasure_rate_large_p(
    k: u16,
    p: u16,
    p_e: f64,
    ratio: f64, // p_e / (1-p_e) precomputed
    p_e_powers: &[f64],
    one_minus_p_e_powers: &[f64],
) -> f64 {
    if p_e >= 1.0 {
        return 1.0;
    }
    if p_e == 0.0 {
        return 0.0;
    }

    let k_usize = k as usize;
    let p_usize = p as usize;
    let mut ps_p: f64 = 0.0;
    let mut plr_1: f64 = 0.0;
    let min_pk = p.min(k) as usize;

    // Part 1: plr_1 computation with precomputed ratio
    for i in 0..=min_pk {
        plr_1 += BINOM[k_usize][i] * ps_p * i as f64;
        ps_p = ratio * (BINOM[p_usize][p_usize - i] + ps_p);
    }
    plr_1 *= p_e_powers[p_usize] * one_minus_p_e_powers[k_usize];

    // Part 2: plr_2 computation with precomputed ratio
    let mut plr_2: f64 = 0.0;
    if p <= k {
        let mut power_p_e = p_e_powers[p_usize] * one_minus_p_e_powers[k_usize - p_usize];

        for j in (p + 1)..=k {
            power_p_e *= ratio; // Use precomputed ratio instead of division
            plr_2 += j as f64 * BINOM[k_usize][j as usize] * power_p_e;
        }
    }

    (plr_1 + plr_2) / (k as f64)
}

/// Computes the probability of failing to decode cycle c.
/// This has complexiy O(k+c)
pub fn calculate_p_fail(
    c: usize,
    k: u16,
    np: &[u16],
    p_e_powers: &[f64],
    one_minus_p_e_powers: &[f64],
) -> f64 {
    // O(c)
    let cumulative_parity: u16 = np.iter().take(c + 1).sum();

    let n = (k + cumulative_parity) as usize;

    if n > MAX_N as usize {
        return 0.0;
    }

    // Failure Condition: Received count < k <--> Erasures > cumulative_parity_sum
    // We sum the probability of all erasure counts that lead to failure.
    // O(k)
    let mut failure_prob = 0.0;
    for erasures in (cumulative_parity + 1) as usize..=n {
        failure_prob += pmf(erasures, n, p_e_powers, one_minus_p_e_powers);
    }

    failure_prob
}

/// Computes the effective RI of a coding configuration in an IID channel with erasure rate p_e
/// This has complexity O(k+c^2) TODO: verify
pub fn get_effective_ri_arq(
    k: u16,
    n_p: &[u16],
    p_e_powers: &[f64],
    one_minus_p_e_powers: &[f64],
) -> f64 {
    let mut expected_parity = 0.0;

    for (i, &p_chunk) in n_p.iter().enumerate() {
        let prob_needed = if i == 0 {
            1.0
        } else {
            // Probability that previous rounds (0..i-1) failed
            calculate_p_fail(i - 1, k, n_p, p_e_powers, one_minus_p_e_powers)
        };

        expected_parity += p_chunk as f64 * prob_needed;
    }
    expected_parity / k as f64
}

#[cfg(test)]
mod tests {
    use rand::{Rng, rngs::ThreadRng};
    use rayon::iter::{IntoParallelRefIterator, ParallelIterator};

    use super::*;

    struct SimulationStats {
        effective_ri: f64,
        effective_loss_rate: f64,
    }

    fn simulate_iid_channel(k: u16, np: &Vec<u16>, p_e: f64) -> SimulationStats {
        let mut rng: ThreadRng = rand::rng();

        let simulation_blocks = 1_000_000;

        let mut loss_rate_per_block: Vec<f64> = Vec::with_capacity(simulation_blocks);
        let mut _total_packets_send: u64 = 0;
        let mut _total_packets_received: u64 = 0;
        let mut total_source_packets_send: u64 = 0;
        let mut _total_source_packets_received: u64 = 0;
        let mut total_parity_packets_send: u64 = 0;
        let mut _total_parity_packets_received: u64 = 0;

        for _block in 0..simulation_blocks {
            let mut packets_received_in_block: u64 = 0;
            let mut source_packets_received_in_block: u64 = 0;

            for round in 0..np.len() {
                if round == 0 {
                    // Source packets and FEC
                    for _packet in 0..k {
                        total_source_packets_send += 1;
                        _total_packets_send += 1;
                        if rng.random_range(0.0..1.0) > p_e {
                            // received
                            _total_packets_received += 1;
                            _total_source_packets_received += 1;
                            packets_received_in_block += 1;
                            source_packets_received_in_block += 1;
                        } else {
                            // lost
                        }
                    }
                }
                // np packets
                for _packet in 0..np[round] {
                    total_parity_packets_send += 1;
                    _total_packets_send += 1;
                    if rng.random_range(0.0..1.0) > p_e {
                        // received
                        _total_parity_packets_received += 1;
                        _total_packets_received += 1;
                        packets_received_in_block += 1;
                    } else {
                        // lost
                    }
                }

                if packets_received_in_block >= k as u64 {
                    // We are done sending, since the block has been decoded.
                    break;
                }
            }
            let effective_loss_rate: f64 = if packets_received_in_block < k as u64 {
                // block failed to decode, loss rate depends on number of source packets received:
                1.0 - (source_packets_received_in_block as f64 / k as f64)
            } else {
                // We got enough packets to decode -> no losses!
                0.
            };
            loss_rate_per_block.push(effective_loss_rate);
        }

        let sim_effective_ri = total_parity_packets_send as f64 / total_source_packets_send as f64;
        let sim_effective_loss = loss_rate_per_block.iter().sum::<f64>() / simulation_blocks as f64;

        // Now lets use our functions

        SimulationStats {
            effective_ri: sim_effective_ri,
            effective_loss_rate: sim_effective_loss,
        }
    }

    struct Precomputation {
        p_e_powers: [f64; 256],
        one_minus_p_e_powers: [f64; 256],
        ratio: f64,
    }
    impl Precomputation {
        pub fn new(p_e: f64) -> Self {
            let one_minus_p_e = 1.0 - p_e;
            let ratio = p_e / one_minus_p_e;
            let mut p_e_powers: [f64; 256] = [1.0; 255 as usize + 1];
            let mut one_minus_p_e_powers = [1.0; 255 as usize + 1];
            for i in 1..=255 as usize {
                p_e_powers[i] = p_e_powers[i - 1] * p_e;
                one_minus_p_e_powers[i] = one_minus_p_e_powers[i - 1] * one_minus_p_e;
            }
            Self {
                p_e_powers,
                one_minus_p_e_powers,
                ratio,
            }
        }
    }

    struct Config {
        k: u16,
        np: Vec<u16>,
        p_e: f64,
    }

    // Takes roughly 70s on my 16-core machine, you gotta have compute to really verify these things.
    fn get_config_grid_set() -> Vec<Config> {
        let mut configs = vec![];

        for k in 1..=10 {
            for p_e_id in 0..9 {
                let p_e: f64 = 0.1 + p_e_id as f64 / 10.;
                for p in 0..10 {
                    for rounds in 0..4 {
                        let mut np: Vec<u16> = vec![0; rounds + 1];
                        for i in 0..p {
                            let len = np.len();
                            np[len - 1 - (i % len)] += 1;
                        }
                        configs.push(Config { k, np, p_e });
                    }
                }
            }
        }
        configs
    }

    #[test]
    fn test_effective_ri() {
        let configs = get_config_grid_set();
        configs.par_iter().for_each(|config| {
            let pc = Precomputation::new(config.p_e);
            let sim_results = simulate_iid_channel(config.k, &config.np, config.p_e);
            let computed_ri = get_effective_ri_arq(
                config.k,
                &config.np,
                &pc.p_e_powers,
                &pc.one_minus_p_e_powers,
            );
            let difference = (sim_results.effective_ri - computed_ri).abs();
            assert!(
                difference < 0.006,
                "Assertion failed for config: k={}, p_e={}, np={:?}\n\
         Expected computed_ri: {}, Got sim_results.effective_ri: {}\n\
         Difference: {} (threshold: 0.006)",
                config.k,
                config.p_e,
                config.np,
                computed_ri,
                sim_results.effective_ri,
                difference
            );
        });
    }

    #[test]
    fn test_effective_loss() {
        let configs = get_config_grid_set();
        configs.par_iter().for_each(|config| {
            let pc = Precomputation::new(config.p_e);
            let sim_results = simulate_iid_channel(config.k, &config.np, config.p_e);
            let computed_loss1 = calc_residual_erasure_rate_large_k(
                config.k,
                config.np.iter().sum(),
                config.p_e,
                pc.ratio,
                &pc.p_e_powers,
                &pc.one_minus_p_e_powers,
            );
            let computed_loss2 = calc_residual_erasure_rate_large_p(
                config.k,
                config.np.iter().sum(),
                config.p_e,
                pc.ratio,
                &pc.p_e_powers,
                &pc.one_minus_p_e_powers,
            );
            let difference1 = (sim_results.effective_loss_rate - computed_loss1).abs();
            assert!(
                difference1 < 0.006,
                "Assertion failed for config: k={}, p_e={}, np={:?}\n\
         Expected computed_loss1: {}, Got sim_results.effective_loss_rate: {}\n\
         Difference: {} (threshold: 0.006)",
                config.k,
                config.p_e,
                config.np,
                computed_loss1,
                sim_results.effective_loss_rate,
                difference1
            );
            let difference2 = (sim_results.effective_loss_rate - computed_loss2).abs();
            assert!(
                difference2 < 0.006,
                "Assertion failed for config: k={}, p_e={}, np={:?}\n\
         Expected computed_loss2: {}, Got sim_results.effective_loss_rate: {}\n\
         Difference: {} (threshold: 0.006)",
                config.k,
                config.p_e,
                config.np,
                computed_loss2,
                sim_results.effective_loss_rate,
                difference2
            );
        });
    }
}
