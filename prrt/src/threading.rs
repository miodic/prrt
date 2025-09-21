use std::{
    thread::{self, JoinHandle},
    time::Duration,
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
            // 1. Setting Thread priority (fallable)
            match set_current_thread_priority(ThreadPriority::Crossplatform(
                ThreadPriorityValue::try_from(OS_THREAD_PRIORITY).unwrap(),
            )) {
                Ok(_) => (),
                Err(e) => println!("WARN: Could not set thread priority of {}: {e}", name),
            };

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

            // 3. Polling loop
            loop {
                let _count = timer.read();

                if !task() {
                    break;
                }
            }
        })
        .unwrap()
}
