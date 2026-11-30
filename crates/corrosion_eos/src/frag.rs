//! Splits UDP datagrams into EOS P2P packets and reassembles them.
//!
//! EOS P2P packets carry at most 1170 bytes, while netcode packets can be a
//! little larger, so big datagrams travel as two or more fragments. Packets
//! are unreliable (like UDP): if a fragment is lost the datagram is dropped
//! and renet's own reliability resends what matters.

use std::collections::VecDeque;

/// Largest EOS P2P packet (`EOS_P2P_MAX_PACKET_SIZE`).
pub const MAX_P2P_PACKET: usize = 1170;
const WHOLE: u8 = 0;
const PART: u8 = 1;
const PART_HEADER: usize = 5;
/// Payload bytes per fragment.
pub const MAX_FRAGMENT_PAYLOAD: usize = MAX_P2P_PACKET - PART_HEADER;
/// Largest datagram the codec accepts (netcode never sends more than ~1300 bytes).
pub const MAX_DATAGRAM: usize = MAX_FRAGMENT_PAYLOAD * 8;

/// Splits outgoing datagrams.
#[derive(Default, Debug)]
pub struct Splitter {
    seq: u16,
}

impl Splitter {
    /// Returns the P2P packets for one datagram (empty if it is too large).
    pub fn split(&mut self, datagram: &[u8]) -> Vec<Vec<u8>> {
        if datagram.len() < MAX_P2P_PACKET {
            let mut p = Vec::with_capacity(datagram.len() + 1);
            p.push(WHOLE);
            p.extend_from_slice(datagram);
            return vec![p];
        }
        if datagram.len() > MAX_DATAGRAM {
            return Vec::new();
        }
        self.seq = self.seq.wrapping_add(1);
        let chunks: Vec<&[u8]> = datagram.chunks(MAX_FRAGMENT_PAYLOAD).collect();
        let count = chunks.len() as u8;
        chunks
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut p = Vec::with_capacity(c.len() + PART_HEADER);
                p.push(PART);
                p.extend_from_slice(&self.seq.to_le_bytes());
                p.push(i as u8);
                p.push(count);
                p.extend_from_slice(c);
                p
            })
            .collect()
    }
}

struct Partial {
    seq: u16,
    count: u8,
    parts: Vec<Option<Vec<u8>>>,
}

/// Reassembles incoming packets into datagrams.
#[derive(Default)]
pub struct Reassembler {
    pending: VecDeque<Partial>,
}

impl Reassembler {
    /// Feeds one P2P packet; returns a complete datagram when one is ready.
    pub fn push(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        let (&kind, rest) = packet.split_first()?;
        match kind {
            WHOLE => Some(rest.to_vec()),
            PART if rest.len() >= PART_HEADER - 1 => {
                let seq = u16::from_le_bytes([rest[0], rest[1]]);
                let (index, count) = (rest[2], rest[3]);
                if count == 0 || index >= count || count > 8 {
                    return None;
                }
                let data = rest[4..].to_vec();
                let slot = match self.pending.iter().position(|p| p.seq == seq && p.count == count) {
                    Some(i) => i,
                    None => {
                        // Keep a small window of datagrams in flight.
                        if self.pending.len() >= 32 {
                            self.pending.pop_front();
                        }
                        self.pending.push_back(Partial { seq, count, parts: vec![None; count as usize] });
                        self.pending.len() - 1
                    }
                };
                let partial = &mut self.pending[slot];
                partial.parts[index as usize] = Some(data);
                if partial.parts.iter().all(Option::is_some) {
                    let done = self.pending.remove(slot)?;
                    Some(done.parts.into_iter().flatten().flatten().collect())
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_datagrams_travel_whole() {
        let mut s = Splitter::default();
        let mut r = Reassembler::default();
        let packets = s.split(b"hello");
        assert_eq!(packets.len(), 1);
        assert_eq!(r.push(&packets[0]).as_deref(), Some(&b"hello"[..]));
    }

    #[test]
    fn large_datagrams_split_and_reassemble_in_any_order() {
        let mut s = Splitter::default();
        let mut r = Reassembler::default();
        let data: Vec<u8> = (0..1300u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut packets = s.split(&data);
        assert_eq!(packets.len(), 2);
        assert!(packets.iter().all(|p| p.len() <= MAX_P2P_PACKET));
        packets.reverse();
        assert_eq!(r.push(&packets[0]), None);
        assert_eq!(r.push(&packets[1]), Some(data));
    }

    #[test]
    fn lost_fragments_do_not_corrupt_later_datagrams() {
        let mut s = Splitter::default();
        let mut r = Reassembler::default();
        let a = vec![1u8; 2000];
        let b = vec![2u8; 2000];
        let pa = s.split(&a);
        let pb = s.split(&b);
        // First half of `a` arrives, the rest is lost; `b` arrives fully.
        assert_eq!(r.push(&pa[0]), None);
        assert_eq!(r.push(&pb[1]), None);
        assert_eq!(r.push(&pb[0]), Some(b));
        // Garbage is ignored.
        assert_eq!(r.push(&[9, 9]), None);
        assert_eq!(r.push(&[]), None);
        assert_eq!(r.push(&[PART, 0, 0, 5, 2]), None);
    }

    #[test]
    fn oversized_datagrams_are_dropped() {
        assert!(Splitter::default().split(&vec![0u8; MAX_DATAGRAM + 1]).is_empty());
    }
}
