//! iPhone QUIC adapter. Only owned bytes and generation IDs cross the Swift
//! boundary. The registry, framing, packet limits and acknowledgement loop
//! are the same as the desktop client.
use super::{
    CompiledSpecification, NetworkSettings, Trust, TrustStore, Verifier, handshake, wait_for_stop,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch};

unsafe extern "C" {
    fn whatever_quic_start(id: u64, host: *const c_char, port: u16, hello: *const u8, size: usize);
    fn whatever_quic_cancel(id: u64);
    fn whatever_quic_read(id: u64);
    fn whatever_quic_write(id: u64, bytes: *const u8, size: usize, datagram: bool);
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static LIVE: LazyLock<Mutex<HashMap<u64, Arc<Callbacks>>>> = LazyLock::new(Default::default);

struct Callbacks {
    verifier: Arc<Verifier>,
    ready: mpsc::Sender<usize>,
    sent: mpsc::Sender<()>,
    data: mpsc::Sender<Vec<u8>>,
    packets: mpsc::Sender<Vec<u8>>,
    closed: watch::Sender<Option<String>>,
}

fn callbacks(id: u64) -> Option<Arc<Callbacks>> {
    LIVE.lock().ok()?.get(&id).cloned()
}

pub struct Endpoint(u64);
impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Ok(mut live) = LIVE.lock() {
            live.remove(&self.0);
        }
        // SAFETY: identifiers are never pointers. Late callbacks are ignored.
        unsafe { whatever_quic_cancel(self.0) };
    }
}

#[derive(Clone)]
pub struct Connection {
    address: String,
    max_datagram: Option<usize>,
    packets: Arc<tokio::sync::Mutex<mpsc::Receiver<Vec<u8>>>>,
    closed: watch::Sender<Option<String>>,
}
impl Connection {
    pub fn remote_address(&self) -> &str {
        &self.address
    }
    pub fn max_datagram_size(&self) -> Option<usize> {
        self.max_datagram
    }
    pub fn close_reason(&self) -> Option<String> {
        self.closed.borrow().clone()
    }
    pub fn close(&self, _: u32, reason: &[u8]) {
        self.closed
            .send_replace(Some(String::from_utf8_lossy(reason).into_owned()));
    }
    pub async fn closed(&self) -> anyhow::Error {
        disconnect(self.closed.subscribe()).await
    }
    pub async fn read_datagram(&self) -> Result<Vec<u8>> {
        self.packets
            .lock()
            .await
            .recv()
            .await
            .context("QUIC datagrams stopped")
    }
}

async fn disconnect(mut rx: watch::Receiver<Option<String>>) -> anyhow::Error {
    let reason = rx
        .wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|v| v.clone())
        .unwrap_or_else(|| "QUIC closed".to_owned());
    anyhow::anyhow!(reason)
}

pub struct SendStream {
    id: u64,
    sent: mpsc::Receiver<()>,
}
impl SendStream {
    async fn write(&mut self, data: &[u8], datagram: bool) -> Result<()> {
        // SAFETY: Swift copies data before returning to this task. One write
        // is active at a time, keeping the shared outgoing byte permit alive.
        unsafe { whatever_quic_write(self.id, data.as_ptr(), data.len(), datagram) };
        self.sent.recv().await.context("QUIC write cancelled")
    }
    pub async fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.write(data, false).await
    }
    pub async fn send_datagram(&mut self, data: &[u8]) -> Result<()> {
        self.write(data, true).await
    }
}

pub struct RecvStream {
    id: u64,
    data: mpsc::Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    cursor: usize,
}
impl RecvStream {
    pub async fn read(&mut self, out: &mut [u8]) -> Result<Option<usize>> {
        if self.cursor == self.chunk.len() {
            // SAFETY: request one bounded chunk. Backpressure propagates from
            // the mod's callback through read_frame to Network.framework.
            unsafe { whatever_quic_read(self.id) };
            self.chunk = self.data.recv().await.context("QUIC read cancelled")?;
            self.cursor = 0;
        }
        let count = out.len().min(self.chunk.len() - self.cursor);
        out[..count].copy_from_slice(&self.chunk[self.cursor..self.cursor + count]);
        self.cursor += count;
        Ok(Some(count))
    }
    pub async fn read_exact(&mut self, mut out: &mut [u8]) -> Result<()> {
        while !out.is_empty() {
            let count = self.read(out).await?.context("truncated QUIC frame")?;
            out = &mut out[count..];
        }
        Ok(())
    }
}

pub(super) async fn connect(
    settings: &NetworkSettings,
    store: Arc<TrustStore>,
    address: &str,
    trust: Trust,
    specification: &CompiledSpecification,
    mut cancellation: watch::Receiver<bool>,
) -> Result<(Endpoint, Connection, SendStream, RecvStream, Arc<Verifier>)> {
    let (host, port) = address
        .rsplit_once(':')
        .context("address must be host:port")?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port: u16 = port.parse().context("invalid port")?;
    ensure!(
        !host.is_empty() && port != 0 && address.len() <= 512,
        "invalid server address"
    );
    let verifier = Verifier::new(
        settings,
        store,
        format!("{}:{port}", host.to_ascii_lowercase()),
        trust,
    )?;
    let host = CString::new(host)?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (ready, mut startup) = mpsc::channel(1);
    let (sent, writes) = mpsc::channel(1);
    let (data, input) = mpsc::channel(1);
    let (packets, datagrams) = mpsc::channel(64);
    let (closed, done) = watch::channel(None);
    let endpoint = Endpoint(id);
    LIVE.lock()
        .map_err(|_| anyhow::anyhow!("QUIC registry unavailable"))?
        .insert(
            id,
            Arc::new(Callbacks {
                verifier: verifier.clone(),
                ready,
                sent,
                data,
                packets,
                closed: closed.clone(),
            }),
        );
    let hello = handshake(specification);
    // SAFETY: Swift copies the host and protocol digest synchronously.
    unsafe { whatever_quic_start(id, host.as_ptr(), port, hello.as_ptr(), hello.len()) };
    let max = tokio::select! {
        result = startup.recv() => result.context("connection cancelled")?,
        error = disconnect(done) => return Err(error),
        _ = tokio::time::sleep(Duration::from_secs(10)) => bail!("connection timed out"),
        _ = wait_for_stop(&mut cancellation) => bail!("connection cancelled"),
    };
    let connection = Connection {
        address: address.to_owned(),
        closed,
        max_datagram: (max > 0).then_some(max),
        packets: Arc::new(tokio::sync::Mutex::new(datagrams)),
    };
    Ok((
        endpoint,
        connection,
        SendStream { id, sent: writes },
        RecvStream {
            id,
            data: input,
            chunk: vec![],
            cursor: 0,
        },
        verifier,
    ))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_quic_verify(
    id: u64,
    trusted: bool,
    der: *const u8,
    len: usize,
) -> bool {
    if der.is_null() || !(1..=1024 * 1024).contains(&len) {
        return false;
    }
    // SAFETY: Security.framework owns the leaf certificate for this call.
    let bytes = unsafe { std::slice::from_raw_parts(der, len) };
    let Some(spki) = super::super::spki::subject_public_key_info(bytes) else {
        return false;
    };
    callbacks(id).is_some_and(|cb| cb.verifier.apple_verify(trusted, spki))
}
#[unsafe(no_mangle)]
extern "C" fn whatever_quic_ready(id: u64, max: usize) {
    if let Some(cb) = callbacks(id) {
        let _ = cb.ready.try_send(max);
    }
}
#[unsafe(no_mangle)]
extern "C" fn whatever_quic_sent(id: u64) {
    if let Some(cb) = callbacks(id) {
        let _ = cb.sent.try_send(());
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_quic_data(id: u64, bytes: *const u8, len: usize, datagram: bool) {
    let Some(cb) = callbacks(id) else { return };
    if bytes.is_null() || !(1..=65536).contains(&len) {
        cb.closed.send_replace(Some("invalid QUIC chunk".into()));
        return;
    }
    // SAFETY: the receive callback borrows a contiguous Data buffer for this call.
    let input = unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec();
    if datagram {
        let _ = cb.packets.try_send(input); // loss is permitted only on the unreliable lane
    } else if cb.data.try_send(input).is_err() {
        cb.closed
            .send_replace(Some("unexpected QUIC stream data".into()));
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_quic_closed(id: u64, reason: *const c_char) {
    if !reason.is_null()
        && let Some(cb) = callbacks(id)
    {
        // SAFETY: Swift provides a temporary, terminated UTF-8 diagnostic.
        let reason = unsafe { CStr::from_ptr(reason) }.to_string_lossy();
        cb.closed
            .send_replace(Some(reason.chars().take(160).collect()));
    }
}
