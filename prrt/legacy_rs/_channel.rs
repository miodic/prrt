use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use crate::constants::{
    CH_INPUT_RINGBUFFER_LEN, CH_WHEEL_MAX_DELAY_US, CH_WHEEL_SIZE, CH_WHEEL_TICK_DURATION_US,
};

/* TODO: remove reference
pub(crate) const CH_WHEEL_TICK_DURATION_US: u64 = 33; // 33 microseconds ~ 100/3
pub(crate) const CH_WHEEL_MAX_DELAY_US: u64 = 1_000_000; // 1 second is a reasonable max.
pub(crate) const CH_WHEEL_SIZE: usize =
    (CH_WHEEL_MAX_DELAY_US / CH_WHEEL_TICK_DURATION_US) as usize; // 30_303 -> 242 KB buffer.
pub(crate) const CH_INPUT_RINGBUFFER_LEN: usize = 4096; // 32.768 Gbps within 1 ms window -> 3 Gbps per 10ms with 1000 byte packets. Good overkill.
*/

struct ScheduledMessage<T> {
    content: T,
    send_time: Instant,
}

struct TimeWheel<T> {
    slots: Vec<VecDeque<T>>,
    current_slot: usize,
    start_time: Instant,
}

impl<T> TimeWheel<T> {
    fn new() -> Self {
        let mut slots = Vec::with_capacity(CH_WHEEL_SIZE);
        for _ in 0..CH_WHEEL_SIZE {
            slots.push(VecDeque::new());
        }

        TimeWheel {
            slots,
            current_slot: 0,
            start_time: Instant::now(),
        }
    }

    fn insert(&mut self, message: T, delay: Duration) {
        let delay_us = delay.as_micros() as u64;
        let ticks = (delay_us + CH_WHEEL_TICK_DURATION_US - 1) / CH_WHEEL_TICK_DURATION_US; // Round up

        // Cap at maximum supported delay
        let ticks = ticks.min(CH_WHEEL_SIZE as u64 - 1);

        let target_slot = (self.current_slot + ticks as usize) % CH_WHEEL_SIZE;
        self.slots[target_slot].push_back(message);
    }

    fn advance_to_current_time(&mut self) -> Vec<T> {
        let now = Instant::now();
        let elapsed_us = now.duration_since(self.start_time).as_micros() as u64;
        let target_slot = (elapsed_us / CH_WHEEL_TICK_DURATION_US) as usize % CH_WHEEL_SIZE;

        let mut ready_messages = Vec::new();

        // Advance wheel and collect all messages from passed slots
        while self.current_slot != target_slot {
            // Collect messages from current slot
            while let Some(msg) = self.slots[self.current_slot].pop_front() {
                ready_messages.push(msg);
            }

            // Advance to next slot
            self.current_slot = (self.current_slot + 1) % CH_WHEEL_SIZE;
        }

        ready_messages
    }

    fn next_tick_time(&self) -> Instant {
        let now = Instant::now();
        let elapsed_us = now.duration_since(self.start_time).as_micros() as u64;
        let next_tick_us =
            ((elapsed_us / CH_WHEEL_TICK_DURATION_US) + 1) * CH_WHEEL_TICK_DURATION_US;
        self.start_time + Duration::from_micros(next_tick_us)
    }
}

pub struct ScheduledSender<T> {
    scheduled_producer: Producer<ScheduledMessage<T>>,
    immediate_producer: Producer<T>,
    shutdown: Arc<AtomicBool>,
    timer_thread: Thread,
}

impl<T: Send + 'static> ScheduledSender<T> {
    pub fn send_with_delay(&mut self, message: T, delay: Duration) {
        let scheduled_msg = ScheduledMessage {
            content: message,
            send_time: Instant::now() + delay,
        };

        if self.scheduled_producer.push(scheduled_msg).is_ok() {
            self.timer_thread.unpark();
        }
    }

    pub fn send_immediate(&mut self, message: T) {
        if self.immediate_producer.push(message).is_ok() {
            self.timer_thread.unpark();
        }
    }
}

impl<T> Drop for ScheduledSender<T> {
    fn drop(&mut self) {
        // Only shutdown if this is the last reference to the sender
        if Arc::strong_count(&self.shutdown) <= 2 {
            // 2 because worker thread also has a reference
            self.shutdown.store(true, Ordering::Relaxed);
            self.timer_thread.unpark();
        }
    }
}

pub fn scheduled_channel<T: Send + 'static>() -> (ScheduledSender<T>, Receiver<T>) {
    let (output_tx, output_rx) = mpsc::channel();
    let (thread_tx, thread_rx) = mpsc::channel();

    let (scheduled_producer, scheduled_consumer) = RingBuffer::<ScheduledMessage<T>>::new(20_000);
    let (immediate_producer, immediate_consumer) = RingBuffer::new(CH_INPUT_RINGBUFFER_LEN);

    let shutdown = Arc::new(AtomicBool::new(false));
    let worker_shutdown = Arc::clone(&shutdown);

    thread::spawn(move || {
        let current_thread = thread::current();
        thread_tx.send(current_thread).unwrap();
        drop(thread_tx);

        let mut time_wheel = TimeWheel::new();
        let mut scheduled_consumer = scheduled_consumer;
        let mut immediate_consumer = immediate_consumer;

        loop {
            // Check for shutdown
            if worker_shutdown.load(Ordering::Relaxed) {
                // Send all remaining immediate messages
                while let Ok(msg) = immediate_consumer.pop() {
                    let _ = output_tx.send(msg);
                }
                // Send all remaining scheduled messages
                for slot in &mut time_wheel.slots {
                    while let Some(msg) = slot.pop_front() {
                        let _ = output_tx.send(msg);
                    }
                }
                break;
            }

            // Process immediate messages first (bypass time wheel)
            while let Ok(msg) = immediate_consumer.pop() {
                if output_tx.send(msg).is_err() {
                    return; // Receiver dropped
                }
            }

            // Pull all available scheduled messages into the time wheel
            while let Ok(scheduled_msg) = scheduled_consumer.pop() {
                let delay = scheduled_msg
                    .send_time
                    .saturating_duration_since(Instant::now());
                if delay == Duration::ZERO {
                    // Send immediately if already due
                    if output_tx.send(scheduled_msg.content).is_err() {
                        return; // Receiver dropped
                    }
                } else if delay <= Duration::from_micros(CH_WHEEL_MAX_DELAY_US) {
                    time_wheel.insert(scheduled_msg.content, delay);
                } else {
                    // Message is beyond our scheduling window, send immediately // TODO: handle properly
                    if output_tx.send(scheduled_msg.content).is_err() {
                        return; // Receiver dropped
                    }
                }
            }

            // Advance time wheel and send ready messages
            let ready_messages = time_wheel.advance_to_current_time();
            for msg in ready_messages {
                if output_tx.send(msg).is_err() {
                    return; // Receiver dropped
                }
            }

            // Calculate next wake time (next tick or when we get new messages)
            let next_tick_time = time_wheel.next_tick_time();
            let now = Instant::now();

            if next_tick_time > now {
                let sleep_duration = next_tick_time - now;
                thread::park_timeout(sleep_duration);
            }
        }
    });

    let timer_thread = thread_rx.recv().unwrap();

    let sender = ScheduledSender {
        scheduled_producer,
        immediate_producer,
        shutdown,
        timer_thread,
    };

    (sender, output_rx)
}
