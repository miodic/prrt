use std::{
    thread::{self, JoinHandle},
    time::Duration,
};

use timerfd::{SetTimeFlags, TimerFd, TimerState};

/// Spawn a thread with timer, priority, and pinning configured.
///
/// The task closure receives a configured `TimerFd` and has full control over
/// the polling loop and return value.
pub fn spawn_thread_with_timer<F, T>(name: &str, interval: Duration, task: F) -> JoinHandle<T>
where
    F: FnOnce(TimerFd) -> T + Send + 'static,
    T: Send + 'static,
{
    let name = name.to_string();
    thread::Builder::new()
        .name(name.clone())
        .spawn(move || {
            // 1. Pin the thread
            pin_thread(&name);

            // 2. Set thread priority (fallible)
            thread_priority(&name);

            // 3. Create and configure high precision timer
            let mut timer = match TimerFd::new_custom(timerfd::ClockId::Monotonic, false, false) {
                Ok(fd) => fd,
                Err(e) => panic!("FATAL: Could not create TimerFd for {}: {e}", name),
            };
            timer.set_state(
                TimerState::Periodic {
                    current: Duration::from_micros(1),
                    interval,
                },
                SetTimeFlags::Default,
            );

            // 4. Execute task with configured timer
            task(timer)
        })
        .unwrap()
}

#[cfg(not(feature = "thread-priority"))]
#[inline]
pub fn thread_priority(_name: &str) {}

#[cfg(feature = "thread-priority")]
pub fn thread_priority(name: &str) {
    use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};
    use crate::constants::OS_THREAD_PRIORITY;

    match set_current_thread_priority(ThreadPriority::Crossplatform(
        ThreadPriorityValue::try_from(OS_THREAD_PRIORITY).unwrap(),
    )) {
        Ok(_) => (),
        Err(e) => eprintln!("WARN: Could not set thread priority of {}: {e}", name),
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
        ("PRRT-receiver", 3),
        ("PRRT-decoder", 4),
        ("PRRT-receive_store", 5),
        ("PRRT-tracing", 6),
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
                eprintln!(
                    "WARN: Could not pin thread {} to core {}: errno {}",
                    name,
                    core,
                    *libc::__errno_location()
                );
            }
        }
    } else {
        eprintln!(
            "THREAD WARNING: {} not found in THREAD_CPU_MAP, could not set affinity.",
            name
        );
    }
}
