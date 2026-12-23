//! Tests use two registries. The deterministic store exercises delivery order,
//! cancellation and rejection without requiring a Steam client in CI.
use super::{Node, RuntimeMode, wait};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use whatever_platform::gaming::{SocketPort, StoreSockets, socket_api::*};

const LOBBY: u64 = 109775241012345678;
const HOST: u64 = 76561198000000001;
const GUEST: u64 = 76561198000000002;

#[derive(Default)]
struct State {
    events: [VecDeque<Frame>; 2],
    packets: [VecDeque<(u32, Vec<u8>)>; 2],
    data: Vec<u8>,
    busy: bool,
    owner: u64,
    accepts: usize,
    joins: usize,
    left: Vec<u64>,
    closed: Vec<u32>,
    guest_member: bool,
    recording: [bool; 2],
    blocked: bool,
    decodes: [usize; 2],
}
struct Side(usize, Arc<Mutex<State>>);
impl StoreSockets for Side {
    fn call(&self, f: &mut Frame, bytes: &mut [u8]) -> i32 {
        let mut bus = self.1.lock().expect("lock");
        let (me, them) = (self.0, 1 - self.0);
        match f.op {
            STATUS => {
                f.id = [HOST, GUEST][me];
                f.value = 1;
                f.listener = 1;
            }
            CREATE => {
                assert_eq!(f.value, 4);
                assert_eq!(f.listener, 0);
                bus.events[me].push_back(Frame {
                    id: LOBBY,
                    tag: f.tag,
                    ..Frame::new(CREATED)
                });
            }
            JOIN => {
                bus.joins += 1;
                bus.events[me].push_back(Frame {
                    id: f.id,
                    tag: f.tag,
                    ..Frame::new(JOINED)
                });
            }
            POLL => {
                if let Some(event) = bus.events[me].pop_front() {
                    *f = event;
                } else {
                    return EMPTY;
                }
            }
            PUBLISH => bus.data = bytes[..f.len as usize].to_vec(),
            OWNER => {
                f.tag = bus.owner;
                f.len = bus.data.len() as u32;
                bytes[..bus.data.len()].copy_from_slice(&bus.data);
            }
            MEMBER => {
                f.value = u32::from(f.tag == HOST || (f.tag == GUEST && bus.guest_member));
                f.tag = bus.owner;
            }
            LISTEN => {
                f.listener = 23;
                assert_eq!(f.value, 42);
            }
            CONNECT => {
                assert_eq!(f.id, HOST);
                assert_eq!(f.value, 42);
                f.handle = 111;
                bus.events[0].push_back(Frame {
                    listener: 23,
                    handle: 222,
                    id: GUEST,
                    value: 1,
                    ..Frame::new(STATE)
                });
            }
            ACCEPT => {
                bus.accepts += 1;
                bus.events[0].push_back(Frame {
                    listener: 23,
                    handle: 222,
                    id: GUEST,
                    value: 3,
                    ..Frame::new(STATE)
                });
                bus.events[1].push_back(Frame {
                    handle: 111,
                    id: HOST,
                    value: 3,
                    ..Frame::new(STATE)
                });
            }
            SEND => {
                if std::mem::take(&mut bus.busy) {
                    return BUSY;
                }
                bus.packets[them].push_back((f.value, bytes[..f.len as usize].to_vec()));
            }
            READ => {
                let Some((mode, data)) = bus.packets[me].pop_front() else {
                    return EMPTY;
                };
                f.value = mode;
                f.len = data.len() as u32;
                bytes[..data.len()].copy_from_slice(&data);
            }
            CLOSE => {
                bus.closed.push(f.handle);
            }
            LEAVE => bus.left.push(f.id),
            VOICE_RATE => f.value = 16000,
            VOICE_ALLOWED if !bus.blocked => {}
            VOICE_START => bus.recording[me] = true,
            VOICE_STOP => bus.recording[me] = false,
            VOICE_READ => {
                if !bus.recording[me] {
                    return EMPTY;
                }
                f.len = 1400;
                bytes[..1400].fill(42);
            }
            VOICE_DECODE => {
                assert_eq!(f.value, 16000);
                let n = f.len as usize;
                assert_eq!(&bytes[..n], &[42; 1400]);
                bytes[n..n + 640].fill(32);
                f.len = 640;
                bus.decodes[me] += 1;
            }
            STOP | INVITE => {}
            _ => return ERROR,
        }
        OK
    }
}
fn nodes(ports: [SocketPort; 2]) -> [Node; 2] {
    let mut list = [
        Node::host(Default::default()),
        Node::new(Default::default(), RuntimeMode::Client),
    ];
    for (node, port) in list.iter_mut().zip(ports) {
        node.registry = std::mem::take(&mut node.registry).with_store(Some(port), "play_test");
    }
    list
}
fn test_pair() -> ([Node; 2], Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State {
        owner: HOST,
        guest_member: true,
        ..State::default()
    }));
    let ports = [0, 1].map(|i| Arc::new(Side(i, state.clone())) as SocketPort);
    (nodes(ports), state)
}
fn host(node: &mut Node) -> String {
    node.operation(json!({"op":"ListenSteam","max_clients":3,"virtual_port":42}))
}
fn join(node: &mut Node, lobby: &str) -> String {
    node.operation(json!({"op":"ConnectSteam","lobby_id":lobby}))
}
fn immediate(node: &mut Node, owner: &str, value: Value) -> anyhow::Result<Value> {
    let request = serde_json::from_value(value)?;
    node.registry
        .dispatch(owner, RuntimeMode::Client, request, "check")
        .expect("synchronous dispatch")
}
fn connected(pair: &mut [Node; 2]) {
    let start = host(&mut pair[0]);
    pair[0].pump();
    assert_eq!(
        pair[0].response(&start).expect("host")["result"]["lobbyId"],
        LOBBY.to_string()
    );
    let token = join(&mut pair[1], &LOBBY.to_string());
    wait(pair, |n| n[1].response(&token).is_some());
    assert_eq!(
        pair[0].connected()[0]["connection"]["steamId"],
        GUEST.to_string()
    );
    assert_eq!(
        pair[1].connected()[0]["connection"]["steamId"],
        HOST.to_string()
    );
}

#[test]
fn voice_consent_loopback_distance_and_authenticated_seats() -> anyhow::Result<()> {
    use crate::audio::AudioManager;
    let audio = AudioManager::headless();
    let (mut pair, bus) = test_pair();
    let mut scene = json!({"action":"update","scene":{
        "seats":[{"seat":1,"position":[0,0,0],"volume":1,"muffled":false},
            {"seat":2,"position":[16,0,0],"volume":1,"muffled":false}],
        "local":1,"volume":1,"right":[1,0,0],"near":2,"range":15,"maxRange":35,
        "transmit":true,"monitor":false
    }});
    let update = |node: &mut Node, req: &Value| {
        node.registry
            .voice("fixture", req.clone(), &audio, true, &mut false)
    };
    assert!(update(&mut pair[0], &scene).is_err());
    connected(&mut pair);
    scene["scene"]["seats"][1]["peer"] = pair[0].connected()[0]["client_id"].clone();
    assert!(
        pair[0]
            .registry
            .voice("other", scene.clone(), &audio, true, &mut true)
            .is_err()
    );
    assert!(
        pair[0]
            .registry
            .voice(
                "fixture",
                json!({"action":"request"}),
                &audio,
                true,
                &mut false
            )
            .is_err()
    );
    assert_eq!(update(&mut pair[0], &scene)?["transmitting"], false);
    assert!(!bus.lock().expect("lock").recording[0]);
    for node in &mut pair {
        node.registry
            .steam
            .session
            .as_mut()
            .expect("session")
            .voice
            .simulate_consent();
    }
    assert_eq!(update(&mut pair[0], &scene)?["transmitting"], true);
    assert!(
        bus.lock().expect("lock").packets[1].is_empty(),
        "outside 15 m"
    );
    scene["scene"]["seats"][1]["position"][0] = json!(2);
    update(&mut pair[0], &scene)?;
    assert_eq!(bus.lock().expect("lock").packets[1].len(), 2);
    pair[1].pump();
    let mut guest = scene.clone();
    guest["scene"]["local"] = json!(2);
    guest["scene"]["monitor"] = json!(true);
    let status = update(&mut pair[1], &guest)?;
    assert_eq!(status["monitoring"], true);
    assert_eq!(status["transmitting"], false);
    assert_eq!(status["levels"]["1"], 1.0);
    assert_eq!(status["levels"]["2"], 1.0);
    assert!(
        bus.lock().expect("lock").packets[0].is_empty(),
        "local loopback"
    );
    pair[1].registry.silence_voice();
    assert!(!bus.lock().expect("lock").recording[1]);
    pair[1].pump();
    guest["scene"]["monitor"] = json!(false);
    // Forge the host's seat. The receiver must attribute the voice to P2.
    guest["scene"]["local"] = json!(1);
    update(&mut pair[1], &guest)?;
    pair[0].pump();
    scene["scene"]["transmit"] = json!(false);
    assert_eq!(update(&mut pair[0], &scene)?["levels"]["2"], 1.0);
    assert!(!bus.lock().expect("lock").recording[0]);
    scene["scene"]["seats"][1]["volume"] = json!(0);
    let count = bus.lock().expect("lock").decodes[0];
    update(&mut pair[1], &guest)?;
    pair[0].pump();
    assert!(update(&mut pair[0], &scene)?["levels"]["2"].is_null());
    assert_eq!(bus.lock().expect("lock").decodes[0], count);
    bus.lock().expect("lock").blocked = true;
    update(&mut pair[1], &guest)?;
    assert!(bus.lock().expect("lock").packets[0].is_empty());
    assert!(pair[0].packets().is_empty() && pair[1].packets().is_empty());
    drop(pair);
    assert_eq!(bus.lock().expect("lock").recording, [false, false]);
    Ok(())
}

#[test]
fn muted_host_relays_only_between_admitted_nearby_guests() -> anyhow::Result<()> {
    use crate::audio::AudioManager;
    use crate::network::voice_wire::{Header, Inbox, send};
    let (mut pair, bus) = test_pair();
    connected(&mut pair);
    let source = pair[0].connected()[0]["client_id"].clone();
    // Attach an established socket on a separate fake bus as the third
    // participant. Its wire output can be examined independently.
    let (mut second, other) = test_pair();
    connected(&mut second);
    let target = second[1].connected()[0]["client_id"].clone();
    let mut socket = second[1]
        .registry
        .steam
        .session
        .as_mut()
        .expect("session")
        .sockets
        .remove(&111)
        .expect("socket");
    socket.identity = GUEST + 1;
    pair[0]
        .registry
        .steam
        .session
        .as_mut()
        .expect("session")
        .sockets
        .insert(111, socket);
    let audio = AudioManager::headless();
    let mut req = json!({"action":"update","scene":{
        "seats":[{"seat":2,"position":[0,0,0],"volume":1,"muffled":false},
                 {"seat":3,"peer":target,"position":[2,0,0],"volume":1,"muffled":false}],
        "local":1,"volume":0,"right":[1,0,0],"near":2,"range":15,"maxRange":35,
        "transmit":false,"monitor":false
    }});
    let mut frame = |seq: u32, req: &Value| -> anyhow::Result<Option<Header>> {
        let forged = Header {
            seat: 1,
            identity: HOST,
            seq,
            range: 65000,
        };
        send(forged, &[42; 1400], |p| {
            bus.lock().expect("lock").packets[0].push_back((2, p.to_vec()));
            true
        });
        pair[0].pump();
        pair[0]
            .registry
            .voice("fixture", req.clone(), &audio, true, &mut false)?;
        let mut output = Inbox::default();
        for (_, packet) in other.lock().expect("lock").packets[0].drain(..) {
            output.receive(&packet);
        }
        assert!(bus.lock().expect("lock").packets[1].is_empty(), "no echo");
        Ok(output.pop().map(|(h, _)| h))
    };
    assert!(frame(1, &req)?.is_none(), "pending guest");
    req["scene"]["seats"][0]["peer"] = source;
    assert_eq!(
        frame(2, &req)?,
        Some(Header {
            seat: 2,
            identity: GUEST,
            seq: 2,
            range: 3500
        })
    );
    assert!(frame(2, &req)?.is_none(), "duplicate");
    assert!(frame(1, &req)?.is_none(), "stale");
    req["scene"]["seats"][1]["position"][0] = json!(36);
    assert!(frame(3, &req)?.is_none(), "out of range");
    assert_eq!(bus.lock().expect("lock").decodes[0], 0);
    Ok(())
}

#[test]
fn handshake_preserves_backpressure_datagrams_and_disconnect() -> anyhow::Result<()> {
    let (mut pair, bus) = test_pair();
    pair[1].pause_connect = true;
    connected(&mut pair);
    let initial = pair[1].connected()[0].clone();
    bus.lock().expect("lock").busy = true;
    let large = "w".repeat(65536);
    pair[0].request(json!({"op":"Broadcast","packet":"chat.message","data":{"body":large}}))?;
    pair[0].pump();
    pair[0].pump();
    assert!(bus.lock().expect("lock").packets[1][0].1.len() < 1024);
    pair[1].pump();
    assert!(pair[1].packets().is_empty());
    pair[1].ack(&initial);
    pair[1].pump();
    assert_eq!(pair[1].packets()[0]["data"]["body"], large);
    pair[1].request(
        json!({"op":"Send","packet":"chat.message","data":{"body":"test"},"delivery":"datagram"}),
    )?;
    pair[1].pump();
    pair[0].pump();
    assert_eq!(pair[0].packets()[0]["transport"], "datagram");
    assert!(pair[1].request(json!({"op":"Send","packet":"chat.message","data":{"body":"t".repeat(1000)},"delivery":"datagram"})).is_err());
    let id = pair[0].connected()[0]["client_id"].clone();
    pair[0].request(json!({"op":"Disconnect","client_id":id}))?;
    pair[0].pump();
    assert!(bus.lock().expect("lock").closed.contains(&222));
    pair[1].request(json!({"op":"Disconnect"}))?;
    pair[0].request(json!({"op":"Stop"}))?;
    assert_eq!(bus.lock().expect("lock").left, [LOBBY, LOBBY]);
    Ok(())
}
#[test]
fn cancelled_and_stale_callbacks_cannot_resurrect_a_lobby() -> anyhow::Result<()> {
    let (mut pair, bus) = test_pair();
    let token = host(&mut pair[0]);
    pair[0].request(json!({"op":"Stop"}))?;
    pair[0].pump();
    assert_eq!(
        pair[0].response(&token).expect("stopped")["error"],
        "endpoint stopped"
    );
    assert_eq!(bus.lock().expect("lock").left, [LOBBY]);
    let first = join(&mut pair[1], &LOBBY.to_string());
    pair[1].request(json!({"op":"Stop"}))?;
    host(&mut pair[0]);
    pair[0].pump();
    let next = join(&mut pair[1], &LOBBY.to_string());
    wait(&mut pair, |n| n[1].response(&next).is_some());
    assert!(pair[1].response(&first).expect("first")["error"].is_string());
    assert_eq!(pair[1].connected().len(), 1);
    assert_eq!(bus.lock().expect("lock").left, [LOBBY]);
    Ok(())
}
#[test]
fn reject_foreign_game_owner_schema_and_bad_arguments() -> anyhow::Result<()> {
    let (mut pair, bus) = test_pair();
    let id = pair[0].id.clone();
    assert!(
        immediate(
            &mut pair[0],
            "other",
            json!({"op":"ListenSteam","registration_id":id})
        )
        .is_err()
    );
    assert!(
        immediate(
            &mut pair[0],
            "fixture",
            json!({"op":"ListenSteam","registration_id":id,"virtual_port":1000})
        )
        .is_err()
    );
    assert!(
        immediate(
            &mut pair[0],
            "fixture",
            json!({"op":"ConnectSteam","registration_id":id,"lobby_id":"bad"})
        )
        .is_err()
    );
    host(&mut pair[0]);
    pair[0].pump();
    let meta: Value = serde_json::from_slice(&bus.lock().expect("lock").data)?;
    for (key, bad) in [
        ("game", "elsewhere"),
        ("wire", "incompatible"),
        ("host", "wrong"),
    ] {
        let mut data = meta.clone();
        data[key] = json!(bad);
        bus.lock().expect("lock").data = serde_json::to_vec(&data)?;
        let token = join(&mut pair[1], &LOBBY.to_string());
        pair[1].pump();
        assert!(pair[1].response(&token).expect("error")["error"].is_string());
    }
    assert_eq!(bus.lock().expect("lock").left, [LOBBY; 3]);
    assert!(pair[0].connected().is_empty());
    Ok(())
}
#[test]
fn membership_is_required_and_invites_do_not_auto_join() -> anyhow::Result<()> {
    let (mut pair, bus) = test_pair();
    bus.lock().expect("lock").events[1].push_back(Frame {
        id: LOBBY,
        ..Frame::new(REQUESTED)
    });
    pair[1].pump();
    let status = immediate(&mut pair[1], "fixture", json!({"op":"SteamStatus"}))?;
    assert_eq!(status["invitation"]["lobbyId"], LOBBY.to_string());
    assert_eq!(bus.lock().expect("lock").joins, 0);
    immediate(
        &mut pair[1],
        "fixture",
        json!({"op":"DismissSteamInvite","lobby_id":LOBBY.to_string()}),
    )?;
    assert!(
        immediate(&mut pair[1], "fixture", json!({"op":"SteamStatus"}))?["invitation"].is_null()
    );
    bus.lock().expect("lock").guest_member = false;
    host(&mut pair[0]);
    pair[0].pump();
    join(&mut pair[1], &LOBBY.to_string());
    pair[1].pump();
    pair[0].pump();
    assert_eq!(bus.lock().expect("lock").accepts, 0);
    bus.lock().expect("lock").guest_member = true;
    wait(&mut pair, |n| !n[0].connected().is_empty());
    assert_eq!(bus.lock().expect("lock").accepts, 1);
    pair[0].registry.detach_store();
    pair[0].pump();
    assert!(pair[0].events.iter().any(|e| e["event"] == "stopped"));
    assert!(pair[0].events.iter().any(|e| e["event"] == "disconnected"));
    Ok(())
}

#[test]
fn reject_changed_identity_wrong_packet_direction_and_stale_listener() {
    let (mut pair, bus) = test_pair();
    connected(&mut pair);
    bus.lock().expect("lock").events[0].push_back(Frame {
        id: HOST,
        handle: 222,
        value: 3,
        listener: 23,
        ..Frame::new(STATE)
    });
    pair[0].pump();
    assert!(pair[0].events.iter().any(|e| e["event"] == "disconnected"));
    bus.lock().expect("lock").events[0].push_back(Frame {
        id: GUEST,
        handle: 888,
        value: 1,
        listener: 123,
        ..Frame::new(STATE)
    });
    pair[0].pump();
    assert!(bus.lock().expect("lock").closed.contains(&888));
    let (mut pair, bus) = test_pair();
    connected(&mut pair);
    pair[0]
        .request(json!({"op":"Broadcast","packet":"chat.message","data":{"body":"wrong"}}))
        .expect("send");
    pair[0].pump();
    let packet = bus.lock().expect("lock").packets[1]
        .pop_front()
        .expect("packet");
    bus.lock().expect("lock").packets[0].push_back(packet);
    pair[0].pump();
    assert!(
        pair[0]
            .events
            .iter()
            .any(|e| e["event"] == "disconnected" && e["reason"] == "wrong packet direction")
    );
}
#[cfg(any(
    target_os = "macos",
    all(
        target_arch = "x86_64",
        not(target_vendor = "uwp"),
        any(windows, target_os = "linux")
    )
))]
#[test]
#[ignore = "Live private Spacewar lobby with one Steam account, requires Steam and its redistributable"]
fn private_spacewar_registry_roundtrip() -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use std::time::{Duration, Instant};
    use whatever_platform::gaming::{Op, Provider, Steam};
    // One callback pump shared between two independent endpoint registries.
    // Forward all calls unchanged, only routing socket/lobby callbacks.
    struct Split(usize, SocketPort, Arc<Mutex<[VecDeque<Frame>; 2]>>);
    impl StoreSockets for Split {
        fn call(&self, f: &mut Frame, data: &mut [u8]) -> i32 {
            if f.op != POLL {
                assert_ne!(f.op, INVITE);
                return self.1.call(f, data);
            }
            let mut queue = self.2.lock().expect("lock");
            if let Some(frame) = queue[self.0].pop_front() {
                *f = frame;
                return OK;
            }
            loop {
                let mut signal = Frame::new(POLL);
                let r = self.1.call(&mut signal, &mut []);
                if r != OK {
                    return r;
                }
                let target = usize::from(
                    signal.op == JOINED || (signal.op == STATE && signal.listener == 0),
                );
                if target == self.0 {
                    *f = signal;
                    return OK;
                }
                queue[target].push_back(signal);
            }
        }
    }
    let mut steam = Steam::start(480)?;
    let port = steam.network().context("missing bridge")?;
    let queues = Arc::new(Mutex::new(Default::default()));
    let mut pair =
        nodes([0, 1].map(|i| Arc::new(Split(i, port.clone(), queues.clone())) as SocketPort));
    let mut pump = |pair: &mut [Node; 2],
                    label: &str,
                    done: &dyn Fn(&[Node; 2]) -> bool|
     -> anyhow::Result<()> {
        let start = Instant::now();
        loop {
            steam.call(Op::Pump, "", 0);
            for node in &mut *pair {
                node.pump();
            }
            if done(pair) {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(26),
                "timeout: {label}"
            );
            std::thread::sleep(Duration::from_millis(6));
        }
    };
    let token = host(&mut pair[0]);
    pump(&mut pair, "create", &|p| p[0].response(&token).is_some())?;
    let id = pair[0].response(&token).context("response")?["result"]["lobbyId"]
        .as_str()
        .context("private lobby not created")?
        .to_owned();
    let token = join(&mut pair[1], &id);
    pump(&mut pair, "connect", &|p| p[1].response(&token).is_some())?;
    let result = pair[1].response(&token).context("join response")?;
    ensure!(
        result["error"].is_null(),
        "Steam join failed: {}",
        result["error"]
    );
    ensure!(result["result"]["lobbyId"] == id, "wrong lobby");
    let payload = "body".repeat(16384);
    pair[1].request(json!({"op":"Send","packet":"chat.message","data":{"body":payload}}))?;
    pump(&mut pair, "guest input", &|p| !p[0].packets().is_empty())?;
    ensure!(
        pair[0].packets()[0]["data"]["body"] == payload,
        "packet mismatch"
    );
    pair[0].request(json!({"op":"Broadcast","packet":"chat.message","data":{"body":"ok"},"delivery":"datagram"}))?;
    pump(&mut pair, "host reply", &|p| !p[1].packets().is_empty())?;
    ensure!(
        pair[1].packets()[0]["data"]["body"] == "ok",
        "reply mismatch"
    );
    // Exercise repeated reliable transfers in both directions. Use synthetic
    // ASCII with enough variety to exercise the actual Steam message buffer
    // rather than a single highly compressible run. No game files are read.
    const CHUNK: usize = 48 * 1024;
    const COUNT: usize = 128;
    const WINDOW: usize = 6;
    let mut state = 0xffaa5111u32;
    let mut block = || -> String {
        (0..CHUNK)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (b'!' + ((state >> 24) % 93) as u8) as char
            })
            .collect()
    };
    for base in (0..COUNT).step_by(WINDOW) {
        for node in &mut pair {
            node.events.clear();
        }
        let count = WINDOW.min(COUNT - base);
        let chunks: Vec<_> = (0..count).map(|_| block()).collect();
        for body in &chunks {
            pair[1].request(json!({"op":"Send","packet":"chat.message","data":{"body":body}}))?;
        }
        pump(&mut pair, "large upload", &|p| {
            p[0].packets().len() >= count
        })?;
        ensure!(pair[0].packets().len() == count, "duplicate upload");
        for (index, body) in chunks.iter().enumerate() {
            ensure!(
                pair[0].packets()[index]["data"]["body"] == *body,
                "upload order or content mismatch"
            );
            pair[0]
                .request(json!({"op":"Broadcast","packet":"chat.message","data":{"body":body}}))?;
        }
        pump(&mut pair, "large broadcast", &|p| {
            p[1].packets().len() >= count
        })?;
        ensure!(pair[1].packets().len() == count, "duplicate broadcast");
        for (packet, body) in pair[1].packets().into_iter().zip(&chunks) {
            ensure!(
                packet["data"]["body"] == *body,
                "broadcast order or content mismatch"
            );
        }
    }
    println!(
        "Verified {} bytes each way via Steam sockets",
        COUNT * CHUNK
    );
    pair[1].request(json!({"op":"Disconnect"}))?;
    pump(&mut pair, "guest departure", &|p| {
        p[0].events.iter().any(|e| e["event"] == "disconnected")
    })?;
    pair[0].request(json!({"op":"Stop"}))?;
    Ok(())
}
