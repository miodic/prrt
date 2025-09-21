pub(crate) mod block_code;

use std::{sync::Arc, thread::JoinHandle};

use rtrb::{Consumer, Producer};

use crate::{
    constants::DECODER_POLLING_INTERVAL, encoder::block_code::CodeBlock, packet::ParityPacket,
    threading::spawn_polling_thread, types::Timestamp,
};

pub struct Encoder {
    encoder_from_sender: Consumer<(u8, Arc<CodeBlock>)>,
    encoder_to_sender: Producer<(ParityPacket, Option<Timestamp>)>,
}
impl Encoder {
    pub fn new(
        encoder_from_sender: Consumer<(u8, Arc<CodeBlock>)>,
        encoder_to_sender: Producer<(ParityPacket, Option<Timestamp>)>,
    ) -> Self {
        Self {
            encoder_from_sender,
            encoder_to_sender,
        }
    }

    fn send_parity(&mut self, parity_packet: ParityPacket, send_deadline: Option<Timestamp>) {
        self.encoder_to_sender
            .push((parity_packet, send_deadline))
            .unwrap_or_else(|e| {
                eprintln!(
                    "ERROR ENCODER: encoder_to_sender ring-buffer full, dropped parity shard {e}"
                );
            });
    }

    pub fn run(mut self) -> JoinHandle<()> {
        spawn_polling_thread("PRRT-encoder", DECODER_POLLING_INTERVAL, move || {
            // TODO: parallelization
            // TODO: encode should work on the packet vector directly to avoid a clone.
            while let Ok((cycle, block)) = self.encoder_from_sender.pop() {
                if cycle == 0 {
                    for shard_idx in block.cycle_shard_indices(cycle as usize) {
                        let parity_packet = block.encode_shard(shard_idx);
                        self.send_parity(parity_packet, None);
                    }
                } else {
                    let send_deadline =
                        block.cycle_start_time + (cycle as u64 * block.cycle_interval_us);
                    for shard_idx in block.cycle_shard_indices(cycle as usize) {
                        let parity_packet = block.encode_shard(shard_idx);
                        self.send_parity(parity_packet, Some(send_deadline));
                    }
                }
            }

            // stop our thread if the sender no longer exists (propagate failure upwards)
            !self.encoder_from_sender.is_abandoned()
        })
    }
}
