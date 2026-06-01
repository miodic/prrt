extern crate alloc;
use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};

use crate::{
    constants::{EXPECTED_PACKETS_PER_TICK, RX_WINDOW_CAPACITY},
    model::{ChannelDelayModel, channel_plr_model::ChannelPlrEstimator},
    packet::{BlockAckPacket, DataPacket, FeedbackPacket, ParityPacket, SourcePacket},
    types::{AtomicSequenceNumberStore, SequenceNumber, Timestamp},
};

pub enum ReceivedPacket {
    Source(SourcePacket),
    Parity(ParityPacket),
    Feedback(FeedbackPacket),
    BlockAck(BlockAckPacket),
}

pub struct TimeSyncUpdate {
    pub clock_offset_micros: i64,
    pub sync_time_micros: u64,
}

pub struct ReceiverOutbox {
    pub send_feedback: Vec<FeedbackPacket>,
    pub send_block_ack: Vec<BlockAckPacket>,
    pub decoder_jobs: Vec<DataPacket>,
    pub time_sync_updates: Vec<TimeSyncUpdate>,
}

impl ReceiverOutbox {
    pub fn new() -> Self {
        Self {
            send_feedback: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            send_block_ack: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            decoder_jobs: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            time_sync_updates: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.send_feedback.clear();
        self.send_block_ack.clear();
        self.decoder_jobs.clear();
    }
}

pub struct ReceiverTracingOutbox {
    pub source_received: Vec<(u64, SequenceNumber)>,
    pub parity_received: Vec<(u64, SequenceNumber, u8, u8)>,
    pub feedback_received: Vec<(u64, SequenceNumber)>,
    pub block_ack_received: Vec<(u64, SequenceNumber, u8)>,
}

impl ReceiverTracingOutbox {
    pub fn new() -> Self {
        Self {
            source_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            parity_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            feedback_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
            block_ack_received: Vec::with_capacity(EXPECTED_PACKETS_PER_TICK),
        }
    }

    pub fn clear(&mut self) {
        self.source_received.clear();
        self.parity_received.clear();
        self.feedback_received.clear();
        self.block_ack_received.clear();
    }
}

pub trait ReceiverTracingRecorder {
    fn record_source_received(&mut self, now_nanos: u64, seq: SequenceNumber) {}
    fn record_parity_received(&mut self, now_nanos: u64, base_seq: SequenceNumber, k: u8, index: u8) {}
    fn record_feedback_received(&mut self, now_nanos: u64, seq: SequenceNumber) {}
    fn record_block_ack_received(&mut self, now_nanos: u64, seq: SequenceNumber, k: u8) {}
}

impl ReceiverTracingRecorder for () {}

pub struct ReceiverCore {
    channel_plr_model: ChannelPlrEstimator<{ RX_WINDOW_CAPACITY as usize / usize::BITS as usize }>,
    local_channel_plr: f64,
}

impl ReceiverCore {
    pub fn new() -> Self {
        Self {
            channel_plr_model: ChannelPlrEstimator::new(),
            local_channel_plr: 0.0,
        }
    }

    pub fn process_network_packets(
        &mut self,
        packets: impl Iterator<Item = ReceivedPacket>,
        now_raw_nanos: u64,
        now_timestamp: Timestamp,
        receiver_delivery_count: u64,
        undelivered_count: u64,
        sender_seqn_store: &AtomicSequenceNumberStore,
        sender_delay_model: &ChannelDelayModel,
        sender_e2e_plr: &AtomicU32,
        sender_channel_plr: &AtomicU32,
        outbox: &mut ReceiverOutbox,
        tracing: &mut impl ReceiverTracingRecorder,
    ) {
        for packet in packets {
            match packet {
                ReceivedPacket::Source(source_packet) => {
                    let source_sequence_number = source_packet.seq().unwrap();
                    tracing.record_source_received(now_raw_nanos, source_sequence_number);
                    self.channel_plr_model.update_packet(now_raw_nanos, source_sequence_number);

                    let e2e_plr = if (receiver_delivery_count + undelivered_count) > 0 {
                        undelivered_count as f64 / (receiver_delivery_count + undelivered_count) as f64
                    } else {
                        0.0
                    };

                    let mut feedback = source_packet.ack(now_timestamp);
                    feedback.set_e2e_plr(e2e_plr.into()).unwrap();
                    feedback.set_channel_plr(self.local_channel_plr.into()).unwrap();
                    outbox.send_feedback.push(feedback);

                    outbox.decoder_jobs.push(DataPacket::SourcePacket(Arc::new(source_packet)));
                }
                ReceivedPacket::Parity(parity_packet) => {
                    if parity_packet.datagram.len() < 2 + ParityPacket::PACKET_HEADER_BYTES {
                        continue;
                    }

                    let parity_packet_base_seqn = parity_packet.base_sequence_number().unwrap();
                    tracing.record_parity_received(
                        now_raw_nanos,
                        parity_packet_base_seqn,
                        parity_packet.block_k().unwrap().into(),
                        parity_packet.block_index().unwrap().into(),
                    );

                    outbox.decoder_jobs.push(DataPacket::ParityPacket(parity_packet));
                }
                ReceivedPacket::Feedback(feedback_packet) => {
                    let t3 = now_timestamp;
                    let t0 = feedback_packet.t0().unwrap();
                    let t1 = feedback_packet.t1().unwrap();
                    let t2 = feedback_packet.t2().unwrap();

                    let forward_delay: u64 = t0.forward_difference(t1);
                    let backward_delay: u64 = t2.forward_difference(t3);

                    let rtt_micros: u64 = forward_delay + backward_delay;
                    let clock_offset_micros: i64 = (forward_delay as i64 - backward_delay as i64) / 2;

                    let seqn = feedback_packet.ack_sequence_number().unwrap();
                    let e2e_plr = feedback_packet.e2e_plr().unwrap();
                    let channel_plr = feedback_packet.channel_plr().unwrap();

                    tracing.record_feedback_received(now_raw_nanos, seqn);

                    outbox.time_sync_updates.push(TimeSyncUpdate {
                        clock_offset_micros,
                        sync_time_micros: t3.micros(),
                    });

                    sender_seqn_store.set(seqn.into());
                    sender_delay_model.update(rtt_micros);
                    sender_e2e_plr.store(e2e_plr.value, Ordering::Relaxed);
                    sender_channel_plr.store(channel_plr.value, Ordering::Relaxed);
                }
                ReceivedPacket::BlockAck(block_ack_packet) => {
                    let seqn = block_ack_packet.ack_sequence_number().unwrap();
                    let k: u8 = block_ack_packet.k().unwrap().into();

                    tracing.record_block_ack_received(now_raw_nanos, seqn, k);

                    sender_seqn_store.set_range(seqn.into(), usize::from(seqn) + k as usize);
                }
            }
        }

        self.local_channel_plr = self.channel_plr_model.get_plr();
    }

    pub fn process_decoder_messages(
        &mut self,
        messages: impl Iterator<Item = (SequenceNumber, u8)>,
        outbox: &mut ReceiverOutbox,
    ) {
        for (base_seqn, k) in messages {
            let block_ack_packet = BlockAckPacket::new(base_seqn, k);
            outbox.send_block_ack.push(block_ack_packet);
        }
    }
}