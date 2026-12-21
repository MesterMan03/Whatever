//! Manual smoke test. Run with the Steam bridge, SDK redistributable and a
//! development steam_appid.txt next to the test executable. No other user needed.
#![cfg(any(
    target_os = "macos",
    all(
        target_arch = "x86_64",
        not(target_vendor = "uwp"),
        any(windows, target_os = "linux")
    )
))]

use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};
use whatever_platform::gaming::{Op, Provider, SocketPort, Steam, socket_api::*};

fn tick(steam: &mut Steam, start: Instant) -> Result<()> {
    ensure!(
        start.elapsed() < Duration::from_secs(18),
        "Steam callback timed out"
    );
    steam.call(Op::Pump, "", 0);
    std::thread::sleep(Duration::from_millis(8));
    Ok(())
}

fn transfer(steam: &mut Steam, p: &SocketPort, a: u32, b: u32) -> Result<()> {
    for (from, to, mode, size) in [(a, b, 0, MAX_MESSAGE), (b, a, 1, 700)] {
        let mut bytes = (0..size).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let mut tx = Frame {
            handle: from,
            value: mode,
            len: size as u32,
            ..Frame::new(SEND)
        };
        ensure!(p.call(&mut tx, &mut bytes) == OK, "send failed");
        let mut incoming = vec![0; MAX_MESSAGE];
        let start = Instant::now();
        loop {
            tick(steam, start)?;
            let mut rx = Frame {
                handle: to,
                ..Frame::new(READ)
            };
            match p.call(&mut rx, &mut incoming) {
                EMPTY => continue,
                OK => ensure!(
                    rx.value == mode && incoming.get(..rx.len as usize) == Some(&bytes[..]),
                    "packet mismatch"
                ),
                _ => anyhow::bail!("read failed"),
            }
            break;
        }
    }
    for handle in [a, b] {
        p.call(
            &mut Frame {
                handle,
                ..Frame::new(CLOSE)
            },
            &mut [],
        );
    }
    Ok(())
}

fn via_lobby(steam: &mut Steam, p: &SocketPort, id: u64, me: u64) -> Result<()> {
    let mut meta = b"private development test".to_vec();
    let mut set = Frame {
        id,
        len: meta.len() as u32,
        ..Frame::new(PUBLISH)
    };
    ensure!(p.call(&mut set, &mut meta) == OK, "publish");
    let mut get = Frame {
        id,
        ..Frame::new(OWNER)
    };
    let mut data = [0; 128];
    ensure!(
        p.call(&mut get, &mut data) == OK
            && get.tag == me
            && data.get(..get.len as usize) == Some(&meta[..]),
        "owner or metadata mismatch"
    );
    let mut member = Frame {
        id,
        tag: me,
        ..Frame::new(MEMBER)
    };
    ensure!(
        p.call(&mut member, &mut []) == OK && member.value == 1 && member.tag == me,
        "membership"
    );
    let mut server = Frame {
        value: 337,
        ..Frame::new(LISTEN)
    };
    ensure!(p.call(&mut server, &mut []) == OK, "listen failed");
    let mut client = Frame {
        value: 337,
        id: me,
        ..Frame::new(CONNECT)
    };
    ensure!(p.call(&mut client, &mut []) == OK, "P2P to self");
    let start = Instant::now();
    let (mut host, mut guest) = (None, false);
    loop {
        tick(steam, start).context("P2P handshake")?;
        let mut ev = Frame::new(POLL);
        if p.call(&mut ev, &mut []) != OK || ev.op != STATE {
            continue;
        }
        if ev.handle != client.handle && ev.listener != server.listener {
            continue;
        }
        ensure!(ev.id == me, "identity mismatch");
        match ev.value {
            1 if ev.listener == server.listener => {
                ensure!(
                    p.call(
                        &mut Frame {
                            handle: ev.handle,
                            ..Frame::new(ACCEPT)
                        },
                        &mut []
                    ) == OK,
                    "accept P2P"
                );
            }
            3 if ev.handle == client.handle => guest = true,
            3 => host = Some(ev.handle),
            4 | 5 => anyhow::bail!("P2P closed before transfer"),
            _ => {}
        }
        if let (Some(a), true) = (host, guest) {
            transfer(steam, p, a, client.handle)?;
            break;
        }
    }
    p.call(
        &mut Frame {
            listener: server.listener,
            ..Frame::new(STOP)
        },
        &mut [],
    );
    Ok(())
}

#[test]
#[ignore = "requires running Steam, the Spacewar App ID and Valve's SDK"]
fn private_lobby_and_p2p() -> Result<()> {
    let mut steam = Steam::start(480)?;
    let p = steam.network().context("missing network ABI")?;
    let mut s = Frame::new(STATUS);
    ensure!(
        p.call(&mut s, &mut []) == OK && s.value != 0 && s.id != 0,
        "Steam offline"
    );
    let mut pair = Frame::new(PAIR);
    ensure!(p.call(&mut pair, &mut []) == OK, "socket pair");
    transfer(&mut steam, &p, pair.handle, pair.listener).context("socket pair")?;
    let mut f = Frame {
        tag: 7,
        value: 4,
        ..Frame::new(CREATE)
    };
    ensure!(p.call(&mut f, &mut []) == OK, "create");
    let start = Instant::now();
    let id = loop {
        tick(&mut steam, start).context("private lobby")?;
        let mut ev = Frame::new(POLL);
        if p.call(&mut ev, &mut []) == OK && ev.op == CREATED && ev.tag == 7 {
            ensure!(ev.id != 0, "lobby creation rejected");
            break ev.id;
        }
    };
    let result = via_lobby(&mut steam, &p, id, s.id);
    p.call(
        &mut Frame {
            id,
            ..Frame::new(LEAVE)
        },
        &mut [],
    );
    result
}
