use std::{
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};
use timerfd::{SetTimeFlags, TimerFd, TimerState};

use crate::constants::OS_THREAD_PRIORITY;

/// Spawn a thread that executes a task at a regular interval.
///
/// Task can break out of the polling loop by returning false.
pub fn spawn_polling_thread<F>(name: &str, interval: Duration, mut task: F) -> JoinHandle<()>
where
    F: FnMut() -> bool + Send + 'static,
{
    let name = name.to_string();
    thread::Builder::new()
        .name(name.clone())
        .spawn(move || {
            // 1. Pin the thread.
            pin_thread(&name);
            // 1. Setting Thread priority (fallable)
           thread_priority(&name);

            // 2. Create a high precision timer.
            let mut timer = match TimerFd::new_custom(timerfd::ClockId::Monotonic, false, false) {
                Ok(fd) => fd,
                Err(e) => panic!("FATAL: Could not create TimerFd for {}: {e}", name),
            };
            timer.set_state(
                TimerState::Periodic {
                    current: Duration::from_micros(1), // not 0, TODO: investigate phase-offsetting the threads to minimize latency.
                    interval,
                },
                SetTimeFlags::Default,
            );

            let mut iteration_count: usize = 0;
            let mut total_duration = Duration::ZERO;
            const LOG_INTERVAL: usize = 10_000;
            // 3. Polling loop
            loop {
                let _count = timer.read();

                let task_start = Instant::now();
                if !task() {
                    break;
                }
                let task_duration = task_start.elapsed();
                total_duration += task_duration;
                iteration_count+=1;

                if iteration_count % LOG_INTERVAL == 0 && (name == String::from("PRRT-decoder") || name == String::from("PRRT-sender"))  {
                    let avg_duration = total_duration / LOG_INTERVAL as u32;
                    println!(
                        "INFO: THREADING TRACE: [{}] Average execution time over last {} iterations: {:.2?}",
                        name, LOG_INTERVAL, avg_duration
                    );
                    // Reset for next interval
                    total_duration = Duration::ZERO;
                }
            }
        })
        .unwrap()
}

#[cfg(not(feature = "thread-priority"))]
#[inline]
pub fn thread_priority(_name: &str) {}

#[cfg(feature = "thread-priority")]
pub fn thread_priority(name: &str) {
    match set_current_thread_priority(ThreadPriority::Crossplatform(
        ThreadPriorityValue::try_from(OS_THREAD_PRIORITY).unwrap(),
    )) {
        Ok(_) => (),
        Err(e) => println!("WARN: Could not set thread priority of {}: {e}", name),
    };
}

#[cfg(not(feature = "thread-pinning"))]
#[inline]
pub fn pin_thread(_name: &str) {}

#[cfg(feature = "thread-pinning")]
pub fn pin_thread(name: &str) {
    use std::mem::size_of;

    const THREAD_CPU_MAP: &[(&str, usize)] = &[
        ("PRRT-controller", 0),
        ("PRRT-sender", 1),
        ("PRRT-encoder", 2),
        ("PRRT-receiver", 9),
        ("PRRT-decoder", 11),
    ];

    // Look up CPU core for this thread
    let core = THREAD_CPU_MAP
        .iter()
        .find(|(thread_name, _)| *thread_name == name)
        .map(|(_, cpu_id)| *cpu_id);

    if let Some(core) = core {
        unsafe {
            let mut cpu_set: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_ZERO(&mut cpu_set);
            libc::CPU_SET(core, &mut cpu_set);

            let result = libc::sched_setaffinity(
                0, // 0 means current thread
                size_of::<libc::cpu_set_t>(),
                &cpu_set,
            );

            if result != 0 {
                println!(
                    "WARN: Could not pin thread {} to core {}: errno {}",
                    name,
                    core,
                    *libc::__errno_location()
                );
            }
        }
    } else {
        eprint!("Thread {name} not found in the THREAD_CPU_MAP, cound not set affinity.");
    }
}
