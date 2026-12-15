//! Minimal Discord desktop IPC. A watch channel bounds pending changes to one
//! latest value, including while the desktop client is offline.
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::watch,
    time::{Duration, Instant, sleep, sleep_until, timeout},
};

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
const MAX_PAYLOAD: usize = 64 * 1024;
const UPDATE_INTERVAL: Duration = Duration::from_secs(4);
const WRITE_TIMEOUT: Duration = Duration::from_millis(300);

#[derive(Clone, PartialEq)]
enum Target {
    Activity(Value),
    Clear,
    Stop,
}

pub(super) struct Client {
    tx: watch::Sender<Target>,
    connected: Arc<AtomicBool>,
    stopped: std::sync::mpsc::Receiver<()>,
}
impl Client {
    pub fn start(application_id: String) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (client, rx, finished) = Self::channel();
        let connected = client.connected.clone();
        std::thread::Builder::new()
            .name("Discord RPC".into())
            .spawn(move || {
                runtime.block_on(worker(
                    &application_id,
                    rx,
                    &connected,
                    whatever_platform::discord::connect,
                ));
                let _ = finished.send(());
            })?;
        Ok(client)
    }

    fn channel() -> (Self, watch::Receiver<Target>, std::sync::mpsc::Sender<()>) {
        let (tx, rx) = watch::channel(Target::Clear);
        let (finished, stopped) = std::sync::mpsc::channel();
        (
            Self {
                tx,
                connected: Arc::default(),
                stopped,
            },
            rx,
            finished,
        )
    }
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
    pub fn set(&self, value: Option<Value>) -> bool {
        let desired = value.map_or(Target::Clear, Target::Activity);
        self.tx.send_if_modified(|previous| {
            if previous == &desired {
                return false;
            }
            *previous = desired;
            true
        });
        !self.tx.is_closed()
    }
    pub fn shutdown(self) {
        let _ = self.tx.send(Target::Stop);
        // Give the final clear a chance to flush, even when quitting the process.
        // Never block game shutdown indefinitely on a stalled desktop client.
        let _ = self.stopped.recv_timeout(Duration::from_millis(150));
    }
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), opcode: u32, bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= MAX_PAYLOAD, "Discord RPC frame too large");
    let mut buffer = Vec::with_capacity(8 + bytes.len());
    buffer.extend(opcode.to_le_bytes());
    buffer.extend((bytes.len() as u32).to_le_bytes());
    buffer.extend_from_slice(bytes);
    timeout(WRITE_TIMEOUT, stream.write_all(&buffer)).await??;
    Ok(())
}

async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Result<(u32, Vec<u8>)> {
    let opcode = stream.read_u32_le().await?;
    let size = stream.read_u32_le().await? as usize;
    ensure!(size <= MAX_PAYLOAD, "Discord RPC frame too large");
    let mut data = vec![0; size];
    stream.read_exact(&mut data).await?;
    Ok((opcode, data))
}

async fn handshake(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), id: &str) -> Result<()> {
    send(
        stream,
        HANDSHAKE,
        &serde_json::to_vec(&json!({"v":1,"client_id":id}))?,
    )
    .await?;
    loop {
        let (opcode, data) = read(stream).await?;
        match opcode {
            PING => send(stream, PONG, &data).await?,
            FRAME if serde_json::from_slice::<Value>(&data)?["evt"] == "READY" => return Ok(()),
            _ => bail!("Discord handshake rejected"),
        }
    }
}

async fn publish(
    stream: &mut (impl AsyncWrite + Unpin),
    activity: &Value,
    nonce: u64,
) -> Result<()> {
    let command = json!({
        "cmd":"SET_ACTIVITY",
        "args":{"pid":std::process::id(),"activity":activity},
        "nonce":nonce.to_string()
    });
    send(stream, FRAME, &serde_json::to_vec(&command)?).await
}

async fn session(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    rx: &mut watch::Receiver<Target>,
    interval: Duration,
) -> Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut sent = Target::Clear;
    let mut next = Instant::now();
    let mut nonce = 0_u64;
    loop {
        // Keep the read future alive across changes and deadlines. Cancelling
        // read_exact while partway through a header would desynchronise IPC.
        let mut frame = std::pin::pin!(read(&mut reader));
        loop {
            let desired = rx.borrow_and_update().clone();
            if desired == Target::Stop || rx.has_changed().is_err() {
                if sent != Target::Clear {
                    publish(&mut writer, &Value::Null, nonce + 1).await?;
                }
                return Ok(());
            }
            let due = if desired == Target::Clear {
                Instant::now()
            } else {
                next
            };
            tokio::select! {
                _=rx.changed()=>{},
                message=&mut frame=>{
                    let (op,bytes)=message?;
                    match op {
                        PING=>send(&mut writer,PONG,&bytes).await?,
                        CLOSE=>bail!("Discord IPC closed"),
                        FRAME=>{
                            let reply:Value=serde_json::from_slice(&bytes)?;
                            if reply["evt"]=="ERROR" {
                                tracing::warn!("Discord rejected a Rich Presence update");
                            }
                        },
                        PONG=>{},
                        _=>bail!("unknown Discord IPC opcode")
                    }
                    break;
                }
                _=sleep_until(due), if desired!=sent=>{
                    let activity=if let Target::Activity(value)=&desired {value} else {&Value::Null};
                    nonce+=1;
                    publish(&mut writer,activity,nonce).await?;
                    next=Instant::now()+interval;
                    sent=desired;
                }
            }
        }
    }
}

async fn stopping(rx: &mut watch::Receiver<Target>) {
    let _ = rx.wait_for(|v| *v == Target::Stop).await;
}

async fn worker<S, F>(
    id: &str,
    mut rx: watch::Receiver<Target>,
    connected: &AtomicBool,
    connect: impl Fn() -> F,
) where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Future<Output = std::io::Result<S>>,
{
    let mut delay = Duration::from_secs(1);
    loop {
        let establish = async {
            let mut socket = connect().await?;
            handshake(&mut socket, id).await?;
            Ok::<_, anyhow::Error>(socket)
        };
        let result = tokio::select! {
            _=stopping(&mut rx)=>return,
            result=timeout(Duration::from_secs(3),establish)=>result,
        };
        if let Ok(Ok(stream)) = result {
            connected.store(true, Ordering::Relaxed);
            delay = Duration::from_secs(1);
            let result = session(stream, &mut rx, UPDATE_INTERVAL).await;
            connected.store(false, Ordering::Relaxed);
            if result.is_ok() {
                return;
            }
        }
        tokio::select! {
            _=stopping(&mut rx)=>return,
            _=sleep(delay)=>{}
        }
        delay = (delay * 2).min(Duration::from_secs(30));
    }
}

#[cfg(test)]
mod tests;
