use super::*;
use tokio::io::duplex;

async fn receive(pipe: &mut (impl AsyncRead + Unpin), op: u32) -> Result<Value> {
    let (opcode, bytes) = timeout(Duration::from_secs(4), read(pipe)).await??;
    assert_eq!(opcode, op);
    Ok(serde_json::from_slice(&bytes)?)
}
async fn ready(pipe: &mut (impl AsyncRead + AsyncWrite + Unpin)) -> Result<()> {
    assert_eq!(
        receive(pipe, HANDSHAKE).await?,
        json!({"v":1,"client_id":"123456789012345678"})
    );
    send(pipe, PING, b"hello").await?;
    assert_eq!(read(pipe).await?, (PONG, b"hello".to_vec()));
    send(
        pipe,
        FRAME,
        br#"{"cmd":"DISPATCH","evt":"READY","data":{}}"#,
    )
    .await
}

#[tokio::test]
async fn only_core_can_publish_and_reconnect_restores_latest_value() -> Result<()> {
    let (client, rx, _closed) = Client::channel();
    let connected = client.connected.clone();
    let host = crate::discord::Discord {
        client: Some(client),
    };
    let invoke = |id: &str, action: &str, details: &str| {
        host.call(
            id,
            &json!({
                "action":action,"activity":{"details":details}
            }),
        )
    };
    assert_eq!(invoke("core", "available", "")?, true);
    assert_eq!(invoke("core", "connected", "")?, false);
    for action in ["available", "connected", "set", "clear"] {
        assert_eq!(invoke("addon", action, "Untrusted")?, false);
    }
    assert!(invoke("core", "set", "").is_err());
    assert_eq!(invoke("core", "set", "Preparing")?, true);
    assert_eq!(invoke("core", "set", "Playing")?, true);

    let (mut first, c1) = duplex(8192);
    let (mut second, c2) = duplex(8192);
    let endpoints = std::sync::Mutex::new(vec![c2, c1]);
    let task = tokio::spawn(async move {
        worker("123456789012345678", rx, &connected, || {
            std::future::ready(
                endpoints
                    .lock()
                    .expect("endpoints")
                    .pop()
                    .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound)),
            )
        })
        .await
    });
    ready(&mut first).await?;
    let playing = receive(&mut first, FRAME).await?;
    assert_eq!(
        playing,
        json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),
        "activity":{"details":"Playing"}},"nonce":"1"})
    );
    assert_eq!(invoke("core", "connected", "")?, true);
    assert_eq!(invoke("core", "set", "Playing")?, true);
    send(&mut first, CLOSE, b"{}").await?;
    timeout(Duration::from_secs(1), async {
        while invoke("core", "connected", "").expect("status") == true {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(invoke("core", "set", "Act II")?, true);
    ready(&mut second).await?;
    assert_eq!(
        receive(&mut second, FRAME).await?["args"]["activity"]["details"],
        "Act II"
    );
    assert_eq!(invoke("core", "clear", "")?, true);
    assert!(receive(&mut second, FRAME).await?["args"]["activity"].is_null());
    drop(host);
    timeout(Duration::from_secs(1), task).await??;
    Ok(())
}

#[tokio::test]
async fn coalesces_changes_during_fragmented_receive_and_clears_on_stop() -> Result<()> {
    let (client, mut rx, _closed) = Client::channel();
    let (mut peer, stream) = duplex(4096);
    let task =
        tokio::spawn(async move { session(stream, &mut rx, Duration::from_millis(75)).await });
    client.set(Some(json!({"state":"A"})));
    assert_eq!(
        receive(&mut peer, FRAME).await?["args"]["activity"]["state"],
        "A"
    );

    // Keep an incomplete header pending while the latest activity changes.
    peer.write_all(&[3, 0]).await?;
    tokio::task::yield_now().await;
    for value in ["A", "B", "C", "C"] {
        client.set(Some(json!({"state":value})));
    }
    assert_eq!(
        receive(&mut peer, FRAME).await?["args"]["activity"]["state"],
        "C"
    );
    peer.write_all(&[0, 0, 3, 0, 0, 0, 9, 8, 7]).await?;
    assert_eq!(
        timeout(Duration::from_secs(1), read(&mut peer)).await??,
        (PONG, vec![9, 8, 7])
    );
    client.set(Some(json!({"state":"C"})));
    assert!(
        timeout(Duration::from_millis(110), peer.read_u8())
            .await
            .is_err()
    );
    let _ = client.tx.send(Target::Stop);
    assert!(receive(&mut peer, FRAME).await?["args"]["activity"].is_null());
    timeout(Duration::from_secs(1), task).await???;
    Ok(())
}

#[tokio::test]
async fn rejects_oversized_packets_before_allocating_and_rejects_bad_handshakes() -> Result<()> {
    let (mut peer, mut stream) = duplex(512);
    peer.write_all(&[1, 0, 0, 0, 255, 255, 255, 255]).await?;
    assert!(read(&mut stream).await.is_err());
    send(&mut peer, FRAME, br#"{"evt":"ERROR"}"#).await?;
    assert!(handshake(&mut stream, "10").await.is_err());
    Ok(())
}

// Use an isolated OS endpoint. The test must never connect to a real Discord client.
#[tokio::test]
async fn local_transport_handshakes_and_clears_the_activity() -> Result<()> {
    #[cfg(windows)]
    let (mut client, mut desktop) = {
        use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
        let name = format!(r"\\?\pipe\whatever-rpc-test-{}", std::process::id());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)?;
        let client = ClientOptions::new().open(&name)?;
        timeout(Duration::from_secs(2), server.connect()).await??;
        (client, server)
    };
    #[cfg(unix)]
    let (mut client, mut desktop) = tokio::net::UnixStream::pair()?;

    let (control, mut rx, _done) = Client::channel();
    let activity = json!({"details":"Local check","buttons":[
        {"label":"Game","url":"https://example.com/game"},
        {"label":"Community","url":"https://example.org/forum"}
    ]});
    assert!(control.set(Some(super::super::activity::parse(&activity)?)));
    timeout(Duration::from_secs(5), async {
        let engine = async {
            handshake(&mut client, "123456789012345678").await?;
            session(client, &mut rx, UPDATE_INTERVAL).await
        };
        let mock = async {
            ready(&mut desktop).await?;
            let set = receive(&mut desktop, FRAME).await?;
            assert_eq!(set["args"]["activity"], activity);
            assert_eq!(set["args"]["pid"], std::process::id());
            control.tx.send(Target::Stop)?;
            let clear = receive(&mut desktop, FRAME).await?;
            assert_eq!(clear["cmd"], "SET_ACTIVITY");
            assert!(clear["args"]["activity"].is_null());
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(engine, mock)
    })
    .await??;
    Ok(())
}
