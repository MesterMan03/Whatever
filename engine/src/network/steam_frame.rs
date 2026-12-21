//! Wire framing for message-oriented Steam sockets. Each datagram is one packet.
//! Reliable packets are split into ordered messages. Only one partial packet can
//! exist per direction and interleaved datagrams don't alter its state.
use super::{
    schema::MAX_BYTES,
    transport::{Delivery, Outgoing},
};
use anyhow::{Result, bail, ensure};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};
use std::io::Write;
use whatever_platform::gaming::socket_api::MAX_MESSAGE;

pub(super) const MAX_DATAGRAM: usize = 1000;
const HEADER: usize = 13;
const RAW: u8 = 1;
const ZLIB: u8 = 2;
const CHUNK: usize = MAX_MESSAGE - HEADER;

pub(super) struct Sending {
    // Keep the byte reservation until Steam has accepted the final chunk.
    packet: Outgoing,
    compressed: Option<Vec<u8>>,
    offset: usize,
}
impl Sending {
    pub fn new(packet: Outgoing) -> Result<Self> {
        let mut compressed = None;
        if matches!(packet.delivery, Delivery::Stream) && packet.bytes.len() >= 2048 {
            let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
            z.write_all(&packet.bytes)?;
            let bytes = z.finish()?;
            if bytes.len() + 64 < packet.bytes.len() {
                compressed = Some(bytes);
            }
        }
        Ok(Self {
            packet,
            compressed,
            offset: 0,
        })
    }
    fn wire(&self) -> &[u8] {
        self.compressed.as_deref().unwrap_or(&self.packet.bytes)
    }
    pub fn write(&self, out: &mut [u8]) -> (usize, u32) {
        let wire = self.wire();
        if matches!(self.packet.delivery, Delivery::Datagram) {
            out[..wire.len()].copy_from_slice(wire);
            return (wire.len(), 1);
        }
        let end = (self.offset + CHUNK).min(wire.len());
        let n = end - self.offset;
        out[0] = if self.compressed.is_some() { ZLIB } else { RAW };
        out[1..5].copy_from_slice(&(self.packet.bytes.len() as u32).to_be_bytes());
        out[5..9].copy_from_slice(&(wire.len() as u32).to_be_bytes());
        out[9..HEADER].copy_from_slice(&(self.offset as u32).to_be_bytes());
        out[HEADER..HEADER + n].copy_from_slice(&wire[self.offset..end]);
        (HEADER + n, 0)
    }
    pub fn advance(&mut self) -> bool {
        self.offset += CHUNK;
        self.offset >= self.wire().len()
    }
}

#[derive(Default)]
pub(super) struct Receiving {
    bytes: Vec<u8>,
    kind: u8,
    size: usize,
    total: usize,
}
impl Receiving {
    pub fn push(&mut self, data: &[u8], datagram: bool) -> Result<Option<(Vec<u8>, Delivery)>> {
        if datagram {
            ensure!(
                (2..=MAX_DATAGRAM).contains(&data.len()),
                "invalid Steam datagram size"
            );
            return Ok(Some((data.to_vec(), Delivery::Datagram)));
        }
        ensure!(
            data.len() > HEADER && data.len() <= MAX_MESSAGE,
            "invalid Steam packet header"
        );
        let u32_at = |i: usize| {
            u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize
        };
        let (kind, size, total, offset) = (data[0], u32_at(1), u32_at(5), u32_at(9));
        ensure!(
            (2..=MAX_BYTES).contains(&size) && total > 0 && total <= size,
            "invalid Steam packet length"
        );
        ensure!(
            (kind == RAW && size == total) || (kind == ZLIB && total < size),
            "unsupported Steam encoding"
        );
        ensure!(
            offset == self.bytes.len()
                && offset < total
                && data.len() - HEADER == (total - offset).min(CHUNK),
            "out-of-order Steam chunk"
        );
        if offset == 0 {
            self.size = size;
            self.total = total;
            self.kind = kind;
        } else if (size, total, kind) != (self.size, self.total, self.kind) {
            bail!("changed Steam fragment metadata");
        }
        self.bytes.extend_from_slice(&data[HEADER..]);
        if self.bytes.len() < total {
            return Ok(None);
        }
        let mut wire = std::mem::take(&mut self.bytes);
        if kind == ZLIB {
            let mut decoded = vec![0; size];
            let mut z = Decompress::new(true);
            let result = z.decompress(&wire, &mut decoded, FlushDecompress::Finish)?;
            ensure!(
                result == Status::StreamEnd
                    && z.total_out() == size as u64
                    && z.total_in() == total as u64,
                "invalid compressed Steam packet"
            );
            wire = decoded;
        }
        Ok(Some((wire, Delivery::Stream)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::transport::Peer;
    use std::sync::Arc;
    fn sending(bytes: &[u8]) -> anyhow::Result<Sending> {
        let (peer, _rx, _close) = Peer::steam("test".into(), 10, 20);
        let (_slot, p) = peer.reserve(Arc::from(bytes), Delivery::Stream)?;
        Sending::new(p)
    }
    #[test]
    fn exact_limit_chunks_lossless_with_an_interleaved_datagram() -> Result<()> {
        let mut state = 1u32;
        let random = (0..MAX_BYTES)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect::<Vec<_>>();
        let mut buf = vec![0; MAX_MESSAGE];
        for body in [random, vec![42; MAX_BYTES]] {
            let mut tx = sending(&body)?;
            let mut rx = Receiving::default();
            let mut chunks = 0;
            loop {
                chunks += 1;
                let (size, value) = tx.write(&mut buf);
                assert_eq!(value, 0);
                assert_eq!(rx.push(b"xx", true)?.expect("datagram").0, b"xx");
                let packet = rx.push(&buf[..size], false)?;
                if tx.advance() {
                    assert_eq!(packet.expect("complete").0, body);
                    break;
                }
                assert!(packet.is_none());
            }
            assert_eq!(chunks, if tx.compressed.is_some() { 1 } else { 17 });
        }
        Ok(())
    }
    #[test]
    fn malformed_packets_are_bounded_and_rejected() -> Result<()> {
        let mut buf = vec![0; MAX_MESSAGE];
        let tx = sending(&vec![0; MAX_BYTES])?;
        let (size, _) = tx.write(&mut buf);
        buf.truncate(size);
        for (start, value) in [(1, u32::MAX), (5, u32::MAX), (9, 123), (1, 10000)] {
            let mut malformed = buf.clone();
            malformed[start..start + 4].copy_from_slice(&value.to_be_bytes());
            assert!(Receiving::default().push(&malformed, false).is_err());
        }
        assert!(Receiving::default().push(&buf[..size - 1], false).is_err());
        buf[HEADER] ^= 0xff;
        assert!(Receiving::default().push(&buf, false).is_err());
        assert!(
            Receiving::default()
                .push(&[0; MAX_DATAGRAM + 1], true)
                .is_err()
        );
        Ok(())
    }
}
