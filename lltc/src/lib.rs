use std::collections::VecDeque;
use std::error::Error;
use std::fmt::Write;
use std::process::Command;
use std::time::Duration;

/// NetworkConfig
/// You can use `NetworkConfig {..default()}` to use default values for unset paramters when constructing.
///
/// Documentation and parameter explanation:
/// https://www.man7.org/linux/man-pages/man8/tc-netem.8.html
/// Limitations:
/// delays are limited by kernel timer resolution (1k Hz = 1ms)
/// tc allows setting delays up to `us` accuracy.
/// it might be possible to achieve low microsecond accuarcy using ipc.
///

#[derive(Debug)]
pub struct NetworkConfig {
    pub device: String,
    pub limit: u32,
    pub delay: DelayConfig,
    pub loss: LossConfig,
    pub corrupt: CorruptConfig,
    pub duplicate: DuplicateConfig,
    pub reorder: ReorderConfig,
    pub rate: RateConfig,
    pub seed: Option<u64>,
}

#[derive(Debug)]
pub struct DelayConfig {
    pub time: Duration,
    pub jitter: Duration,
    pub correlation: f32,
    pub distribution: Distribution,
}

#[derive(Debug)]
pub struct LossConfig {
    pub kind: LossKind,
    pub ecn: bool,
}

#[derive(Debug)]
pub enum LossKind {
    Random {
        rate: f32,
        correlation: f32,
    },
    State {
        p13: f32,
        p31: f32,
        p32: f32,
        p23: f32,
        p14: f32,
    },
    GilbertElliot {
        p: f32,
        r: f32,
        h: f32,
        k: f32,
    },
}

#[derive(Debug)]
pub struct CorruptConfig {
    pub rate: f32,
    pub correlation: f32,
}

#[derive(Debug)]
pub struct DuplicateConfig {
    pub rate: f32,
    pub correlation: f32,
}

#[derive(Debug)]
pub struct ReorderConfig {
    pub rate: f32,
    pub correlation: f32,
    pub gap: u32,
}

#[derive(Debug)]
pub struct RateConfig {
    pub bitrate: u64,
    pub packet_overhead: i32,
    pub cell_size: u32,
    pub cell_overhead: i32,
}

#[derive(Debug)]
pub enum Distribution {
    Uniform,
    Normal,
    Pareto,
    ParetoNormal,
    File(String),
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            device: String::from("lo"),
            limit: 15000, // LIMIT = (Bandwidth * Delay * Safety_Factor) / (MTU * 8)
            delay: DelayConfig::default(),
            loss: LossConfig::default(),
            corrupt: CorruptConfig::default(),
            duplicate: DuplicateConfig::default(),
            reorder: ReorderConfig::default(),
            rate: RateConfig::default(),
            seed: None,
        }
    }
}

impl Default for DelayConfig {
    fn default() -> Self {
        Self {
            time: Duration::from_millis(0),
            jitter: Duration::from_millis(0),
            correlation: 0.0,
            distribution: Distribution::Normal,
        }
    }
}

impl Default for LossConfig {
    fn default() -> Self {
        Self {
            kind: LossKind::Random {
                rate: 0.0,
                correlation: 0.0,
            },
            ecn: false,
        }
    }
}

impl Default for CorruptConfig {
    fn default() -> Self {
        Self {
            rate: 0.0,
            correlation: 0.0,
        }
    }
}

impl Default for DuplicateConfig {
    fn default() -> Self {
        Self {
            rate: 0.0,
            correlation: 0.0,
        }
    }
}

impl Default for ReorderConfig {
    fn default() -> Self {
        Self {
            rate: 0.0,
            correlation: 0.0,
            gap: 0,
        }
    }
}

impl Default for RateConfig {
    fn default() -> Self {
        Self {
            bitrate: 0,
            packet_overhead: 0,
            cell_size: 0,
            cell_overhead: 0,
        }
    }
}

impl NetworkConfig {
    pub fn apply(&self) -> Result<(), Box<dyn Error>> {
        // Build the base command
        let mut cmd = format!("tc qdisc replace dev {} root netem", self.device);

        // Add limit
        write!(cmd, " limit {}", self.limit)?;

        // Add delay configuration
        if self.delay.time.as_micros() > 0 {
            write!(cmd, " delay {}us", self.delay.time.as_micros())?;

            if self.delay.jitter.as_micros() > 0 {
                write!(cmd, " {}us", self.delay.jitter.as_micros())?;

                if self.delay.correlation > 0.0 {
                    write!(cmd, " {}%", self.delay.correlation * 100.0)?;
                }

                match self.delay.distribution {
                    Distribution::Uniform => write!(cmd, " distribution uniform")?,
                    Distribution::Normal => write!(cmd, " distribution normal")?,
                    Distribution::Pareto => write!(cmd, " distribution pareto")?,
                    Distribution::ParetoNormal => write!(cmd, " distribution paretonormal")?,
                    Distribution::File(ref path) => write!(cmd, " distribution {}", path)?,
                }
            }
        }

        // Add loss configuration
        match &self.loss.kind {
            LossKind::Random { rate, correlation } => {
                if *rate > 0.0 {
                    write!(cmd, " loss random {}%", rate * 100.0)?;
                    if *correlation > 0.0 {
                        write!(cmd, " {}%", correlation * 100.0)?;
                    }
                }
            }
            LossKind::State {
                p13,
                p31,
                p32,
                p23,
                p14,
            } => {
                write!(cmd, " loss state {}", p13)?;
                if *p31 > 0.0 {
                    write!(cmd, " {}%", p31 * 100.0)?;
                }
                if *p32 > 0.0 {
                    write!(cmd, " {}%", p32 * 100.0)?;
                }
                if *p23 > 0.0 {
                    write!(cmd, " {}%", p23 * 100.0)?;
                }
                if *p14 > 0.0 {
                    write!(cmd, " {}%", p14 * 100.0)?;
                }
            }
            LossKind::GilbertElliot { p, r, h, k } => {
                write!(cmd, " loss gemodel {}%", p * 100.0)?;
                if *r > 0.0 {
                    write!(cmd, " {}%", r * 100.0)?;
                }
                if *h > 0.0 {
                    write!(cmd, " {}%", h * 100.0)?;
                }
                if *k > 0.0 {
                    write!(cmd, " {}%", k * 100.0)?;
                }
            }
        }

        if self.loss.ecn {
            cmd.push_str(" ecn");
        }

        // Add corrupt configuration
        if self.corrupt.rate > 0.0 {
            write!(cmd, " corrupt {}%", self.corrupt.rate * 100.0)?;
            if self.corrupt.correlation > 0.0 {
                write!(cmd, " {}%", self.corrupt.correlation * 100.0)?;
            }
        }

        // Add duplicate configuration
        if self.duplicate.rate > 0.0 {
            write!(cmd, " duplicate {}%", self.duplicate.rate * 100.0)?;
            if self.duplicate.correlation > 0.0 {
                write!(cmd, " {}%", self.duplicate.correlation * 100.0)?;
            }
        }

        // Add reorder configuration
        if self.reorder.rate > 0.0 {
            write!(cmd, " reorder {}%", self.reorder.rate * 100.0)?;
            if self.reorder.correlation > 0.0 {
                write!(cmd, " {}%", self.reorder.correlation * 100.0)?;
            }
            if self.reorder.gap > 0 {
                write!(cmd, " gap {}", self.reorder.gap)?;
            }
        }

        // Add rate configuration
        if self.rate.bitrate > 0 {
            write!(cmd, " rate {}bit", self.rate.bitrate)?;
            if self.rate.packet_overhead != 0 {
                write!(cmd, " {}", self.rate.packet_overhead)?;
                if self.rate.cell_size > 0 {
                    write!(cmd, " {}", self.rate.cell_size)?;
                    if self.rate.cell_overhead != 0 {
                        write!(cmd, " {}", self.rate.cell_overhead)?;
                    }
                }
            }
        }

        // Add seed if specified
        match self.seed {
            Some(s) => {
                write!(cmd, " seed {}", s)?;
            }
            None => (),
        }
        println!("Applying: `tc {}`", &cmd[3..]);
        let cmd: Vec<&str> = cmd.split_whitespace().collect();
        // Execute the command
        let output = Command::new("tc").args(cmd[1..].iter()).output()?;

        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Failed to apply tc configuration: {}", error).into());
        }

        Ok(())
    }
}

#[derive(Debug)]
pub struct NetworkConfigurationScheduler {
    queue: VecDeque<NetworkConfig>,
    current_device: Option<String>,
}

impl NetworkConfigurationScheduler {
    pub fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            current_device: None,
        }
    }

    /// Queue a new network configuration
    pub fn queue(&mut self, nc: NetworkConfig) {
        // Store the device name if this is the first config
        match &self.current_device {
            Some(cd) => {
                if *cd != nc.device {
                    panic!("All configurations must use the same device");
                }
            }
            None => self.current_device = Some(nc.device.clone()),
        }

        self.queue.push_back(nc);
    }

    /// Apply the next configuration in the queue
    /// Returns Ok(true) if a configuration was applied
    /// Returns Ok(false) if the queue was empty
    pub fn apply_next(&mut self) -> Result<(), Box<dyn Error>> {
        if let Some(next_config) = self.queue.pop_front() {
            next_config.apply()?;
        } else {
            panic!("network scheduler queue empty, fix this.")
        }
        Ok(())
    }

    /// Remove the tc configuration
    pub fn cleanup(&self) -> Result<(), Box<dyn Error>> {
        return match &self.current_device {
            Some(device) => {
                let cmd = format!("tc qdisc del dev {} root", device);

                let output = Command::new("sh").arg("-c").arg(&cmd).output()?;

                if !output.status.success() {
                    let error = String::from_utf8_lossy(&output.stderr);
                    return Err(format!("Failed to cleanup tc configuration: {}", error).into());
                }
                Ok(())
            }
            None => Ok(()),
        };
    }
}

impl Drop for NetworkConfigurationScheduler {
    fn drop(&mut self) {
        if let Err(e) = self.cleanup() {
            eprintln!("Error during cleanup: {}", e);
        }
    }
}

impl Default for NetworkConfigurationScheduler {
    fn default() -> Self {
        Self::new()
    }
}
