// ---- F69 step 4e-5a: the picture of a capture comes up in chunks and is the answer; the room for pictures is bounded; nothing is left ----

fn b64(bytes: &[u8]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(bytes)
}
/// A picture of this many bytes (not a real one: the server does not read it).
fn picture(size: usize) -> Vec<u8> {
    (0..size).map(|n| (n % 251) as u8).collect()
}
fn frame_to(order: &str, offset: usize, bytes: &[u8]) -> Command {
    Command::Frame {
        order: order.into(),
        offset: offset as u64,
        data: b64(bytes),
    }
}
fn named(size: usize) -> Value {
    json!({"frame": {"mime": "image/png", "size": size}})
}
/// A capture of the phone that is out on the machine: its id.
async fn capture_taken(p: &Phoned, limit: u64) -> String {
    let id = put(p, "capture", json!({}), limit);
    assert_eq!(orders_taken(p).await[0]["order"], id.as_str());
    id
}
/// The picture goes up in chunks of the most the machine may send, in order.
async fn send_picture(p: &Phoned, id: &str, bytes: &[u8]) {
    for (n, chunk) in bytes.chunks(protocol::UP_CHUNK).enumerate() {
        let offset = n * protocol::UP_CHUNK;
        let said = ask(&p.server, &p.machine, frame_to(id, offset, chunk)).await;
        assert_eq!(said.0, 200, "chunk {n}: {}", said.1);
    }
}

#[tokio::test]
async fn a_capture_comes_up_in_chunks_and_phones_is_told_the_picture_whole() {
    let p = phoned().await;
    for size in [1, 262_144, 600_000, 8 * 1024 * 1024] {
        // Made before the order: its time is not spent on this.
        let bytes = picture(size);
        let id = capture_taken(&p, 10_000).await;
        no_hurry(&p.server);
        send_picture(&p, &id, &bytes).await;
        let told = ask(&p.server, &p.machine, reply_with(&id, "done", named(size))).await;
        assert_eq!(told.0, 200, "{size}: {}", told.1);
        assert_eq!(
            end_of(&p.heard, &id).await,
            json!({"status": "done", "frame": {"mime": "image/png", "base64": b64(&bytes)}}),
            "{size}"
        );
        nothing_left(&p.server);
    }
}

#[tokio::test]
async fn a_chunk_that_is_not_the_next_or_too_big_or_for_no_capture_is_refused_and_keeps_nothing() {
    let p = phoned().await;
    let app = fleet_app(&p.server, crew_source(&[]));
    let (_root, other, _) = enrolled(&p.server, &app, "bob").await;
    let bytes = picture(300_000);
    let id = capture_taken(&p, 10_000).await;
    no_hurry(&p.server);
    // Another machine; an order nobody was given; not the next offset (before or after the end); too big a chunk; not base64.
    assert_eq!(
        ask(&p.server, &other, frame_to(&id, 0, &bytes[..10]))
            .await
            .0,
        403
    );
    let unknown = nonce().unwrap();
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&unknown, 0, &bytes[..10]))
            .await
            .0,
        403
    );
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&id, 5, &bytes[..10]))
            .await
            .0,
        409
    );
    assert_eq!(
        ask(
            &p.server,
            &p.machine,
            frame_to(&id, 0, &picture(protocol::UP_CHUNK + 1))
        )
        .await
        .0,
        400
    );
    let not_base64 = Command::Frame {
        order: id.clone(),
        offset: 0,
        data: "!!!".into(),
    };
    assert_eq!(ask(&p.server, &p.machine, not_base64).await.0, 400);
    assert_eq!(
        p.server
            .read(|book| book.fleet.frames.get(&id).cloned())
            .unwrap(),
        Some(vec![])
    );
    // What is refused left nothing: the picture goes up from the start, and then a repeated chunk is out of order.
    send_picture(&p, &id, &bytes).await;
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&id, 0, &bytes[..10]))
            .await
            .0,
        409
    );
    assert_eq!(
        p.server
            .read(|book| book.fleet.frames.get(&id).cloned())
            .unwrap(),
        Some(bytes.clone())
    );
    assert_eq!(
        ask(
            &p.server,
            &p.machine,
            reply_with(&id, "done", named(300_000))
        )
        .await
        .0,
        200
    );
    assert_eq!(end_of(&p.heard, &id).await["status"], "done");
    // A picture past 8 MiB: the last byte that would make it more is refused, the 8 MiB before it were taken.
    let most = picture(8 * 1024 * 1024);
    let id = capture_taken(&p, 10_000).await;
    no_hurry(&p.server);
    send_picture(&p, &id, &most).await;
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&id, 8 * 1024 * 1024, &[1]))
            .await
            .0,
        400
    );
    assert_eq!(
        ask(
            &p.server,
            &p.machine,
            reply_with(&id, "refused", json!({"code": "invalid"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(end_of(&p.heard, &id).await, refused_with("invalid"));
    nothing_left(&p.server);
    // An order that is not a capture has no picture; one that is answered has no more room.
    let tap = put(&p, "shell", json!({"command": "input tap 1 1"}), 10_000);
    assert_eq!(orders_taken(&p).await[0]["order"], tap.as_str());
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&tap, 0, &bytes[..10]))
            .await
            .0,
        400
    );
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&tap, "done", json!({})))
            .await
            .0,
        200
    );
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&tap, 0, &bytes[..10]))
            .await
            .0,
        403
    );
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&id, 0, &bytes[..10]))
            .await
            .0,
        403
    );
}

#[tokio::test]
async fn an_answer_that_does_not_name_the_picture_that_was_sent_is_refused_and_the_order_waits_on()
{
    let p = phoned().await;
    let id = capture_taken(&p, 10_000).await;
    send_picture(&p, &id, &picture(1000)).await;
    for (status, data) in [
        // No picture named, the picture of another size, an empty one, a kind that is not a picture, other fields, a size that is not a number.
        ("done", json!({})),
        ("done", named(999)),
        ("done", named(1001)),
        (
            "done",
            json!({"frame": {"mime": "text/html", "size": 1000}}),
        ),
        (
            "done",
            json!({"frame": {"mime": "image/jpeg", "size": 1000}}),
        ),
        (
            "done",
            json!({"frame": {"mime": "image/png", "size": 1000, "base64": "AA=="}}),
        ),
        (
            "done",
            json!({"frame": {"mime": "image/png", "size": "1000"}}),
        ),
        (
            "done",
            json!({"frame": {"mime": "image/png", "size": 1000}, "serial": "x"}),
        ),
    ] {
        let said = ask(&p.server, &p.machine, reply_with(&id, status, data.clone()))
            .await
            .0;
        assert_eq!(said, 400, "{data}");
    }
    assert!(ends_of(&p.heard, &id).is_empty());
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&id, "done", named(1000)))
            .await
            .0,
        200
    );
    assert_eq!(end_of(&p.heard, &id).await["frame"]["mime"], "image/png");
    // A picture of nothing, a picture for another verb.
    let id = capture_taken(&p, 10_000).await;
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&id, "done", named(0)))
            .await
            .0,
        400
    );
    assert_eq!(
        ask(
            &p.server,
            &p.machine,
            reply_with(&id, "refused", json!({"code": "not_connected"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(end_of(&p.heard, &id).await, refused_with("not_connected"));
    nothing_left(&p.server);
    let tap = put(&p, "shell", json!({"command": "input tap 1 1"}), 10_000);
    assert_eq!(orders_taken(&p).await[0]["order"], tap.as_str());
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&tap, "done", named(10)))
            .await
            .0,
        400
    );
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&tap, "done", json!({})))
            .await
            .0,
        200
    );
    assert_eq!(end_of(&p.heard, &tap).await, json!({"status": "done"}));
}

#[tokio::test]
async fn the_room_for_pictures_is_32_mib_and_a_capture_that_does_not_fit_is_not_given() {
    let p = phoned().await;
    // Four captures are out (4 x 8 MiB); the fifth is told at once as not given (`timeout`: safe to ask again).
    let mut out = Vec::new();
    for _ in 0..4 {
        out.push(capture_taken(&p, 10_000).await);
    }
    let fifth = put(&p, "capture", json!({}), 10_000);
    assert!(orders_taken(&p).await.is_empty());
    assert_eq!(end_of(&p.heard, &fifth).await, refused_with("timeout"));
    // Another verb does not need room.
    let tap = put(&p, "shell", json!({"command": "input tap 1 1"}), 10_000);
    assert_eq!(orders_taken(&p).await[0]["order"], tap.as_str());
    // The room of one that is over is free again.
    let refused = || json!({"code": "not_connected"});
    let said = reply_with(&out[0], "refused", refused());
    assert_eq!(ask(&p.server, &p.machine, said).await.0, 200);
    out[0] = capture_taken(&p, 10_000).await;
    for id in &out {
        let said = reply_with(id, "refused", refused());
        assert_eq!(ask(&p.server, &p.machine, said).await.0, 200);
    }
    let said = reply_with(&tap, "done", json!({}));
    assert_eq!(ask(&p.server, &p.machine, said).await.0, 200);
    nothing_left(&p.server);
}

#[tokio::test]
async fn a_capture_whose_time_is_out_or_whose_machine_is_ended_leaves_no_byte() {
    let p = phoned().await;
    // Out of time after its chunks: the bytes are gone with the order, and a late chunk or reply is refused.
    let bytes = picture(600_000);
    let id = capture_taken(&p, 10_000).await;
    no_hurry(&p.server);
    send_picture(&p, &id, &bytes).await;
    // The time is out from now on: the late chunk itself finds that.
    end_taken_at(&p.server, std::time::Instant::now());
    assert_eq!(
        ask(&p.server, &p.machine, frame_to(&id, 600_000, &[1]))
            .await
            .0,
        403
    );
    assert_eq!(
        ask(
            &p.server,
            &p.machine,
            reply_with(&id, "done", named(600_000))
        )
        .await
        .0,
        403
    );
    p.server.push().await;
    nothing_left(&p.server);
    assert!(ends_of(&p.heard, &id).is_empty());
    // One that is not given stands for no room.
    let bad = put(&p, "capture", json!({"a": 1}), 5000);
    assert!(orders_taken(&p).await.is_empty());
    assert_eq!(end_of(&p.heard, &bad).await, refused_with("invalid"));
    nothing_left(&p.server);
    // The machine is ended while it sends: told at once and nothing left.
    let app = fleet_app(&p.server, crew_source(&[]));
    let (_root, machine, _) = enrolled(&p.server, &app, "dora").await;
    let order = put(&p, "capture", json!({}), 10_000);
    let (_, told) = ask(&p.server, &machine, poll(None)).await;
    assert_eq!(told["orders"][0]["order"], order.as_str());
    assert_eq!(
        ask(&p.server, &machine, frame_to(&order, 0, &picture(1000)))
            .await
            .0,
        200
    );
    let (status, told) = call(
        &app,
        person_access("dora", false),
        false,
        "POST",
        "/fleet/revoke",
        Some(json!({"machine": machine.identity.id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{told}");
    assert_eq!(
        end_of(&p.heard, &order).await,
        refused_with("timeout_delivered")
    );
    nothing_left(&p.server);
}
