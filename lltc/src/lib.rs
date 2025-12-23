use std::collections::VecDeque;
use std::error::Error;
use std::fmt::Write;
use std::process::Command;
use std::time::Duration;

/// NetworkConfig
///
/// Documentation and parameter explanation:
/// https://www.man7.org/linux/man-pages/man8/tc-netem.8.html
/// Limitations:
/// delays are limited by kernel timer resolution (1k Hz = 1ms)
/// tc allows setting delays up to `us` accuracy.
/// it might be possible to achieve low microsecond accuarcy using ipc.
///
/// The lltc wrapper was written with heavy generative AI assistence of Gemini 3 pro thinking,
/// and manually reviewed and revised by me.
#[derive(Debug)]
pub struct NetworkConfig {
    pub device: String,
    pub delay: DelayConfig,
    pub loss: LossConfig,
    pub sender_port: Option<u16>,
    pub receiver_port: Option<u16>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            device: String::from("lo"),
            delay: DelayConfig::default(),
            loss: LossConfig::default(),
            sender_port: None,
            receiver_port: None,
        }
    }
}

impl NetworkConfig {
    /// Helper to execute TC commands
    fn run_tc(&self, args: &[&str]) -> Result<(), Box<dyn Error>> {
        let output = Command::new("tc").args(args).output()?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            // Ignore benign errors during setup/teardown if acceptable
            if !error.contains("No such file or directory") && !error.contains("File exists") {
                return Err(format!("tc error: {}\n cmd: tc {:?}", error, args).into());
            }
        }
        Ok(())
    }

    /// Helper to generate netem parameter string
    fn get_netem_params(&self, include_loss: bool) -> Result<String, Box<dyn Error>> {
        let mut params = String::from("limit 15000");

        if self.delay.time.as_micros() > 0 {
            write!(params, " delay {}us", self.delay.time.as_micros())?;
        }

        if include_loss {
            match &self.loss.kind {
                LossKind::GilbertElliot { p, r, h, k } => {
                    write!(params, " loss gemodel {}%", p * 100.0)?;
                    if *r > 0.0 {
                        write!(params, " {}%", r * 100.0)?;
                    }
                    if *h > 0.0 {
                        write!(params, " {}%", h * 100.0)?;
                    }
                    if *k > 0.0 {
                        write!(params, " {}%", k * 100.0)?;
                    }
                }
            }
        }
        Ok(params)
    }

    /// Initial Setup: Deletes root, adds PRIO, filters, and initial NETEM qdiscs
    pub fn apply_init(&self) -> Result<(), Box<dyn Error>> {
        // 1. Clean slate
        let _ = self.run_tc(&["qdisc", "del", "dev", &self.device, "root"]);

        if let (Some(sport), Some(dport)) = (self.sender_port, self.receiver_port) {
            // Asymmetric Setup

            // Root PRIO: Unclassified -> Band 2 (1:3) [No Shape]
            // Band 0 (1:1) -> Sender -> Receiver [Shape]
            // Band 1 (1:2) -> Receiver -> Sender [Shape]
            let priomap = "2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2";
            let prio_cmd = format!("bands 3 priomap {}", priomap);
            let mut root_args = vec![
                "qdisc",
                "add",
                "dev",
                &self.device,
                "root",
                "handle",
                "1:",
                "prio",
            ];
            root_args.extend(prio_cmd.split_whitespace());
            self.run_tc(&root_args)?;

            // Band 0 (1:1) Initial NETEM (Handle 10:)
            let params_lossy = self.get_netem_params(true)?;
            let mut band0_args = vec![
                "qdisc",
                "add",
                "dev",
                &self.device,
                "parent",
                "1:1",
                "handle",
                "10:",
                "netem",
            ];
            band0_args.extend(params_lossy.split_whitespace());
            self.run_tc(&band0_args)?;

            // Band 1 (1:2) Initial NETEM (Handle 20:)
            let params_lossless = self.get_netem_params(false)?;
            let mut band1_args = vec![
                "qdisc",
                "add",
                "dev",
                &self.device,
                "parent",
                "1:2",
                "handle",
                "20:",
                "netem",
            ];
            band1_args.extend(params_lossless.split_whitespace());
            self.run_tc(&band1_args)?;

            // Filters
            let sport_str = sport.to_string();
            let dport_str = dport.to_string();

            // Filter: Sender (sport) -> Receiver (dport) => Flow 1:1
            self.run_tc(&[
                "filter",
                "add",
                "dev",
                &self.device,
                "protocol",
                "ip",
                "parent",
                "1:0",
                "prio",
                "1",
                "u32",
                "match",
                "ip",
                "sport",
                &sport_str,
                "0xffff",
                "match",
                "ip",
                "dport",
                &dport_str,
                "0xffff",
                "flowid",
                "1:1",
            ])?;

            // Filter: Receiver (sport=dport) -> Sender (dport=sport) => Flow 1:2
            self.run_tc(&[
                "filter",
                "add",
                "dev",
                &self.device,
                "protocol",
                "ip",
                "parent",
                "1:0",
                "prio",
                "1",
                "u32",
                "match",
                "ip",
                "sport",
                &dport_str,
                "0xffff",
                "match",
                "ip",
                "dport",
                &sport_str,
                "0xffff",
                "flowid",
                "1:2",
            ])?;
        } else {
            // Legacy Symmetric Setup
            let params = self.get_netem_params(true)?;
            let mut args = vec!["qdisc", "add", "dev", &self.device, "root", "netem"];
            args.extend(params.split_whitespace());
            self.run_tc(&args)?;
        }
        Ok(())
    }

    /// Change NETEM parameters on existing qdiscs without deleting them.
    /// This prevents packet loss of currently buffered packets.
    pub fn apply_update(&self) -> Result<(), Box<dyn Error>> {
        if let (Some(_), Some(_)) = (self.sender_port, self.receiver_port) {
            // --- Asymmetric Update ---
            // Update Band 0 (Handle 10:)
            let params_lossy = self.get_netem_params(true)?;
            let mut band0_args = vec![
                "qdisc",
                "change",
                "dev",
                &self.device,
                "parent",
                "1:1",
                "handle",
                "10:",
                "netem",
            ];
            band0_args.extend(params_lossy.split_whitespace());
            self.run_tc(&band0_args)?;

            // Update Band 1 (Handle 20:)
            let params_lossless = self.get_netem_params(false)?;
            let mut band1_args = vec![
                "qdisc",
                "change",
                "dev",
                &self.device,
                "parent",
                "1:2",
                "handle",
                "20:",
                "netem",
            ];
            band1_args.extend(params_lossless.split_whitespace());
            self.run_tc(&band1_args)?;
        } else {
            // Legacy Update
            let params = self.get_netem_params(true)?;
            let mut args = vec!["qdisc", "change", "dev", &self.device, "root", "netem"];
            args.extend(params.split_whitespace());
            self.run_tc(&args)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct DelayConfig {
    pub time: Duration,
}

impl Default for DelayConfig {
    fn default() -> Self {
        Self {
            time: Duration::from_millis(0),
        }
    }
}

#[derive(Debug)]
pub struct LossConfig {
    pub kind: LossKind,
}

impl Default for LossConfig {
    fn default() -> Self {
        Self {
            kind: LossKind::GilbertElliot {
                p: 0.0,
                r: 0.0,
                h: 0.0,
                k: 0.0,
            },
        }
    }
}

#[derive(Debug)]
pub enum LossKind {
    GilbertElliot { p: f32, r: f32, h: f32, k: f32 },
}

#[derive(Debug)]
pub struct NetworkConfigurationScheduler {
    queue: VecDeque<NetworkConfig>,
    current_device: Option<String>,
    initialized: bool, // Track if structure is set up
}

impl Default for NetworkConfigurationScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkConfigurationScheduler {
    pub fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            current_device: None,
            initialized: false,
        }
    }

    pub fn queue(&mut self, nc: NetworkConfig) {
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

    pub fn apply_next(&mut self) -> Result<(), Box<dyn Error>> {
        if let Some(next_config) = self.queue.pop_front() {
            if !self.initialized {
                // First run: Build the tree
                next_config.apply_init()?;
                self.initialized = true;
            } else {
                // Subsequent runs: Update parameters only
                next_config.apply_update()?;
            }
        } else {
            panic!("network scheduler queue empty.")
        }
        Ok(())
    }

    pub fn cleanup(&self) -> Result<(), Box<dyn Error>> {
        match &self.current_device {
            Some(device) => {
                let _ = Command::new("tc")
                    .args(&["qdisc", "del", "dev", device, "root"])
                    .output();
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl Drop for NetworkConfigurationScheduler {
    fn drop(&mut self) {
        if let Err(e) = self.cleanup() {
            eprintln!("Error during cleanup: {}", e);
        }
    }
}
