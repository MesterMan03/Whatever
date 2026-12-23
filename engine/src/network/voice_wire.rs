//! Reserved Steam datagrams, independent of reliable game packet assembly.
//! Only completed, recent frames are delivered. A lost fragment never stalls others.
use super::steam_frame::MAX_DATAGRAM;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

pub(super) const PREFIX: [u8; 2] = [255, 255];
const HEADER: usize = 19;
const CHUNK: usize = MAX_DATAGRAM - HEADER;
pub(super) const LIMIT: usize = CHUNK * 8;
const TTL: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Header {
    pub seat: u8,
    pub identity: u64,
    pub seq: u32,
    pub range: u16,
}
pub(super) fn send(h: Header, data: &[u8], mut transmit: impl FnMut(&mut [u8]) -> bool) {
    if data.len() > LIMIT {
        return;
    }
    let mut buf = [0; MAX_DATAGRAM];
    buf[..2].copy_from_slice(&PREFIX);
    buf[2] = h.seat;
    buf[3..11].copy_from_slice(&h.identity.to_be_bytes());
    buf[11..15].copy_from_slice(&h.seq.to_be_bytes());
    buf[15..17].copy_from_slice(&h.range.to_be_bytes());
    buf[17] = data.len().div_ceil(CHUNK) as u8;
    for (index, part) in data.chunks(CHUNK).enumerate() {
        buf[18] = index as u8;
        buf[HEADER..HEADER + part.len()].copy_from_slice(part);
        if !transmit(&mut buf[..HEADER + part.len()]) {
            break;
        }
    }
}

struct Pending {
    start: Instant,
    header: Header,
    parts: Vec<Option<Vec<u8>>>,
}
#[derive(Default)]
pub(super) struct Inbox {
    budget: Option<(Instant, usize)>,
    pending: HashMap<(u8, u32), Pending>,
    ready: VecDeque<(Instant, Header, Vec<u8>)>,
}
impl Inbox {
    pub fn receive(&mut self, data: &[u8]) {
        if !(HEADER + 1..=MAX_DATAGRAM).contains(&data.len()) || !data.starts_with(&PREFIX) {
            return;
        }
        let now = Instant::now();
        let budget = self.budget.get_or_insert((now, 0));
        if budget.0.elapsed() >= Duration::from_secs(1) {
            *budget = (now, 0);
        }
        // Bound both bytes and fragment/decoder calls, including a relaying host.
        budget.1 += data.len().max(512);
        if budget.1 > 192 * 1024 {
            return;
        }
        let h = Header {
            seat: data[2],
            identity: u64::from_be_bytes(std::array::from_fn(|i| data[3 + i])),
            seq: u32::from_be_bytes(std::array::from_fn(|i| data[11 + i])),
            range: u16::from_be_bytes([data[15], data[16]]),
        };
        let (n, i) = (data[17] as usize, data[18] as usize);
        if n > 8 || i >= n || (i + 1 < n && data.len() != MAX_DATAGRAM) {
            return;
        }
        self.pending.retain(|_, p| p.start.elapsed() < TTL);
        let key = (h.seat, h.seq);
        if self.pending.len() >= 16 && !self.pending.contains_key(&key) {
            return;
        }
        let p = self.pending.entry(key).or_insert_with(|| Pending {
            start: now,
            header: h,
            parts: vec![None; n],
        });
        if p.header != h || p.parts.len() != n || p.parts[i].is_some() {
            return;
        }
        p.parts[i] = Some(data[HEADER..].to_vec());
        if p.parts.iter().all(Option::is_some) {
            let frame = p.parts.iter().flatten().flatten().copied().collect();
            if self.ready.len() == 16 {
                self.ready.pop_front();
            }
            self.ready.push_back((p.start, h, frame));
            self.pending.remove(&key);
        }
    }
    pub fn pop(&mut self) -> Option<(Header, Vec<u8>)> {
        while let Some((at, h, bytes)) = self.ready.pop_front() {
            if at.elapsed() < TTL {
                return Some((h, bytes));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reordered_duplicate_lost_and_invalid_fragments() {
        let h = Header {
            seat: 2,
            seq: 7,
            range: 1500,
            identity: 42,
        };
        let payload = vec![42; LIMIT - 3];
        let mut packets = Vec::new();
        send(h, &payload, |p| {
            packets.push(p.to_vec());
            true
        });
        let mut inbox = Inbox::default();
        for p in packets.iter().rev().take(7) {
            inbox.receive(p);
            inbox.receive(p);
        }
        assert!(inbox.pop().is_none());
        let mut invalid = packets[0].clone();
        invalid[17] = 255;
        inbox.receive(&invalid);
        assert!(inbox.pop().is_none());
        inbox.receive(&packets[0]);
        assert_eq!(inbox.pop(), Some((h, payload)));
        assert!(inbox.pop().is_none());
    }
}
