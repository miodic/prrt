use core::array;

use alloc::vec::Vec;
use alloc::vec;

use crate::constants::{EXPECTED_PACKETS_PER_TICK, PRRT_TICK_DURATION_MICROS};
use crate::types::Timestamp;
use crate::types::timestamp::TimestampInnerType;

// WHEEL_MIN_TIME time defines the timewheel slot resolution, aka the shortest slot duration is `WHEEL_MIN_TIME`.
const WHEEL_MIN_TIME: TimestampInnerType = PRRT_TICK_DURATION_MICROS;
// WHEEL_MAX_TIME defines the maximum time that the wheel needs to support, which we set to the largest representable delay of our timestamps.
const WHEEL_MAX_TIME: TimestampInnerType = Timestamp::MASK;

const WHEEL_SLOTS: usize = 256;

const LAYERS: usize = {
    assert!(
        WHEEL_MIN_TIME != 0,
        "Base unit cannot be 0, time step must be positive for the timewheel to make sense."
    );

    let mut layer: usize = 0;
    let mut layer_time_range: TimestampInnerType =
        WHEEL_MIN_TIME.saturating_mul(WHEEL_SLOTS as TimestampInnerType);
    loop {
        // as long as we do not yet support MAX_TIME add a layer.
        if WHEEL_MAX_TIME > layer_time_range {
            layer += 1;
            layer_time_range =
                layer_time_range.saturating_mul(WHEEL_SLOTS as TimestampInnerType / 2);
        } else {
            break;
        }
    }
    layer
};



/// LayeredTimeWheel with smooth wheel transitions
///
/// To implement smooth transition of elements, we force coarser wheels to have slot intervals of 1/2 * wheel_size * finer_wheel_interval.
/// Once the lowest slot of the coarser wheel fully overlaps (1/2 of its elements) then we transition that wheel over 1/2 * wheel_size steps. 
#[derive(Debug)]
pub struct LayeredTimeWheel<T> {
    previous_advance_time: Timestamp,
    wheels: [[Vec<(Timestamp, T)>; WHEEL_SLOTS]; LAYERS], // send when current_slot reaches usize
    element_drain_per_step: [usize; LAYERS],
    current_slot: [u8; LAYERS],
    pub element_count: usize,
}

impl<T: core::fmt::Debug> LayeredTimeWheel<T> {
    pub fn new(start_time: Timestamp) -> Self {
        let wheels = array::from_fn(|_| array::from_fn(|_| Vec::new()));

        LayeredTimeWheel {
            previous_advance_time: start_time,
            wheels,
            element_drain_per_step: [0; LAYERS],
            current_slot: [0u8; LAYERS],
            element_count: 0,
        }
    }

    /// Insert a new message into the timewheel with specified deadline.
    ///
    ///  const slot: u64 = 100 * 128 * 256; // example slot 3276800 is in wheel 2, position 100.  
    ///  const s1: u64 = slot >> 8; // = 12800  
    ///  const s2: u64 = s1 >> 7; // = 100  
    ///
    ///  const slot_2: u64 = 100 * 256; // example slot 25600 is in wheel 1, position 100.  
    ///  const s1_2: u64 = slot_2 >> 8; // = 100
    pub fn insert(&mut self, message: T, deadline: Timestamp) {
        self.element_count += 1;
        let reference_time = self.previous_advance_time;
        if deadline.is_before(reference_time) {
            // The timewheel will immediately return expired entries, as cleaning the packet store is done at a higher level.
            self.wheels[0][self.current_slot[0] as usize].push((deadline, message));
        } else {
            // compute the number of slots the wheel needs to advance before sending the message,
            // wrapping add them to current_slot.
            let slots_until_deadline: usize = reference_time
                .forward_difference(deadline)
                .div_euclid(WHEEL_MIN_TIME) as usize; // TODO: evauate if ceil or floor makes sense here.
            let wheel = if slots_until_deadline < 256 {
                0usize
            } else {
                let msb = 63 - slots_until_deadline.leading_zeros() as usize;
                msb.saturating_sub(8) / 7 + 1
            };
            // slots, wheel -> slot in wheel
            let offset: u8 = if wheel == 0 {
                slots_until_deadline as u8
            } else {
                ((slots_until_deadline >> (1 + 7 * wheel)) as u8).wrapping_sub(1) // 8 + 7 * (wheel - 1) = 1 + 7 * wheel
            };

            self.wheels[wheel][self.current_slot[wheel].wrapping_add(offset) as usize]
                .push((deadline, message));
        }
    }

    /// Advances the time wheel to the specified time.
    ///
    /// This function computes the difference between the previous_advance_time and `time`.
    pub fn advance(&mut self, now: Timestamp, tracer: &mut impl TimeWheelTracer) -> Vec<Vec<(Timestamp, T)>> {
        tracer.record_advance_start(now);
        let mut remaining_time_delta = self.previous_advance_time.forward_difference(now);

        // This is #slots of the lowest wheel / 2 * slot time
        const MAX_ADVANCE_STEP: TimestampInnerType =
            (WHEEL_SLOTS / 2) as TimestampInnerType * WHEEL_MIN_TIME as TimestampInnerType;

        // We step for as many MAX_ADVANCE_STEP as needed to saturate remaining_time_delta and collect the expired entries.
        // In practive, this should never iterate, and remaining_time_delta should roughly equal WHEEL_MIN_TIME (1 Slot).
        let mut ret: Vec<Vec<(Timestamp, T)>> = vec![];
        while remaining_time_delta > 0 {
            let step_delta = remaining_time_delta.min(MAX_ADVANCE_STEP);
            let expired_entries = self.advance_step_to(step_delta, tracer);
            ret.extend(expired_entries);
            remaining_time_delta = remaining_time_delta.saturating_sub(step_delta);
        }
        tracer.record_advance_end(ret.iter().map(|e| e.len()).sum::<usize>());
        ret
    }

    /// This lives in slot-space
    fn advance_step_to(&mut self, delta: TimestampInnerType, tracer: &mut impl TimeWheelTracer) -> Vec<Vec<(Timestamp, T)>> {
        let mut ret: Vec<Vec<(Timestamp, T)>> = vec![];
        // We have to advance by this many slots:
        // TODO: analyze and enforce the lower bound for TimestampInnerType WRT WHEEL_MIN_TIME * (WHEEL_SLOTS / 2), it needs to be big enough for this time-span.
        let slot_count = (delta as usize) / (WHEEL_MIN_TIME as usize);
        // Nothing to do
        if slot_count == 0 {
            return ret;
        }
        // This invariant guarantees all to-be expired slots to exist on the lowest wheel, aka no shifting required.
        debug_assert!(slot_count <= (WHEEL_SLOTS / 2)); // This means it fits into a byte.
        debug_assert!(slot_count > 0); // This means we have something to do.
        let slot_count = slot_count as u8;

        let wheel_0_start_slot: u8 = self.current_slot[0];
        let (wheel_0_end_slot, crossed_255) = wheel_0_start_slot.overflowing_add(slot_count);
        let crossed_127: bool =
            wheel_0_end_slot.wrapping_sub(128) < wheel_0_start_slot.wrapping_sub(128);

        // 1. simply prune slot_count slots out of the lowest wheel:
        for slot_offset in 0..slot_count {
            let slot = wheel_0_start_slot.wrapping_add(slot_offset);
            let expired = self.wheels[0][slot as usize].drain(..).collect::<Vec<_>>();
            self.element_count -= expired.len();
            ret.push(expired);
        }

        // Wheel 0 is done, we need to update all relevant meta information
        self.previous_advance_time =
            self.previous_advance_time + (slot_count as TimestampInnerType * WHEEL_MIN_TIME);
        self.current_slot[0] = wheel_0_end_slot;

        // Boundaries porpagate from lower wheels to higher ones. (if a higher level wheel is at a boundary, all lower ones are as well.)
        let mut boundary = crossed_127 || crossed_255;
        for wheel in 1..LAYERS {
            let drain_slot: usize = self.current_slot[wheel].wrapping_sub(1) as usize;
            if boundary {
                // this wheel just crossed a boundary.
                // 1. empty the current drain slot:
                let mut moved_count = 0;
                while let Some((deadline, message)) = self.wheels[wheel][drain_slot].pop() {
                    self.element_count -= 1;
                    self.insert(message, deadline);
                    moved_count += 1;
                }
                if moved_count > 0 { tracer.record_cascade(wheel, moved_count); }
                // set element_drain_per_step for the new drain slot.
                self.element_drain_per_step[wheel] = self.wheels[wheel]
                    [self.current_slot[wheel] as usize]
                    .len()
                    .div_ceil(128usize.pow(wheel as u32));

                // move current_slot of the current wheel, making the current slot the drain one and the next the current.
                let (increment, wrap) = self.current_slot[wheel].overflowing_add(1);
                self.current_slot[wheel] = increment;

                // check if we crossed a boundary for the next layer
                if !wrap && self.current_slot[wheel] != 128 {
                    boundary = false; // disable boundary for all higher wheels.
                }
            } else {
                // No boundary, process normally.
                let mut drained = vec![];
                for _ in 0..self.element_drain_per_step[wheel] {
                    if let Some(element) = self.wheels[wheel][drain_slot].pop() {
                        drained.push(element);
                    };
                }
                let moved_count = drained.len();
                for (deadline, message) in drained {
                    self.element_count -= 1;
                    self.insert(message, deadline);
                }
                if moved_count > 0 { tracer.record_cascade(wheel, moved_count); }
            }
        }

        ret
    }
}


#[derive(Default)]
pub struct TimeWheelTracingData {
    pub advance_start: Vec<(u64, Timestamp)>,
    pub advance_end: Vec<(u64, usize)>,
    pub cascade: Vec<(usize, usize)>, 
}

impl TimeWheelTracingData {
    pub fn new() -> Self {
        Self {
            advance_start: Vec::with_capacity(1),
            advance_end: Vec::with_capacity(1),
            cascade: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.advance_start.clear();
        self.advance_end.clear();
        self.cascade.clear();
    }
}

pub trait TimeWheelTracer {
    fn record_advance_start(&mut self, target: Timestamp) {}
    fn record_advance_end(&mut self, elements_expired: usize) {}
    fn record_cascade(&mut self, wheel_level: usize, elements_moved: usize) {}
}

impl TimeWheelTracer for () {}