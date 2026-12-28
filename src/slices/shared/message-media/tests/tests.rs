//! MEDIA delivery 1: storage, rights, types, limits, quota and ranges of attachments.
use super::*;
use app_core::access::Principal;
use axum::{body::to_bytes, http::Request};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tower::ServiceExt;

static N: AtomicU64 = AtomicU64::new(0);

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Rig {
    tmp: Tmp,
    app: Router,
    store: SliceStore,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR rest of a picture";

fn rig_with_quota(quota: u64) -> Rig {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("hornhoof-media-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = MediaState::new(
        Store::new(dir.join("data"), quota),
        Arc::new(|t: &Thread| {
            matches!(t, Thread::Direct(a) if a == "mira" || a == "lev")
                || matches!(t, Thread::Meeting(s) if s == "task/t1" || s == "task/t2")
        }),
        Arc::new(|| 1_000_000),
    );
    // "lev" is the guest's own agent, "mira" the captain's.
    state.mine = Arc::new(|person, agent| person == "guest" && agent == "lev");
    // The guest does the task "t2".
    state.does = Arc::new(|person, task| person == "guest" && task == "t2");
    let store = state.store.clone();
    Rig {
        tmp: Tmp(dir),
        app: routes(state),
        store,
    }
}

fn rig() -> Rig {
    rig_with_quota(64 * 1024 * 1024)
}

fn access(owner: bool, external: bool) -> Access {
    Access {
        user: Some(Principal {
            id: if owner { "captain" } else { "guest" }.into(),
            name: "X".into(),
            email: "x@example.test".into(),
            owner,
        }),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

async fn call(rig: &Rig, req: Request<Body>, who: Option<Access>) -> Response {
    let mut req = req;
    if let Some(a) = who {
        req.extensions_mut().insert(a);
    }
    rig.app.clone().oneshot(req).await.unwrap()
}

fn post(thread: &str, body: &[u8], name: &str, mime: &str) -> Request<Body> {
    Request::post(format!("/{thread}/media"))
        .header("x-file-name", name)
        .header(header::CONTENT_TYPE, mime)
        .body(Body::from(body.to_vec()))
        .unwrap()
}

async fn json_of(res: Response) -> serde_json::Value {
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

async fn upload_png(rig: &Rig) -> serde_json::Value {
    let res = call(
        rig,
        post(
            "direct:mira",
            PNG,
            "%D1%84%D0%BE%D1%82%D0%BE.png",
            "image/png",
        ),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_of(res).await
}

#[tokio::test]
async fn an_owner_uploads_reads_and_removes_a_photo_and_the_space_is_freed() {
    let rig = rig();
    let r = upload_png(&rig).await;
    let id = r["id"].as_str().unwrap().to_owned();
    assert!(media::valid_id(&id), "the server issues 32 hex: {id}");
    assert_eq!(r["name"], "фото.png");
    assert_eq!(r["type"], "image/png");
    assert_eq!(r["size"], PNG.len());

    let get = || {
        Request::get(format!("/direct:mira/media/{id}"))
            .body(Body::empty())
            .unwrap()
    };
    let res = call(&rig, get(), Some(access(true, false))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let h = res.headers().clone();
    assert_eq!(h[header::CONTENT_TYPE], "image/png");
    assert!(
        h[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
    assert!(
        h[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("inline")
    );
    assert_eq!(to_bytes(res.into_body(), 1 << 20).await.unwrap(), PNG);

    let used = Store::new(rig.tmp.0.join("data"), 1 << 30)
        .used_bytes()
        .unwrap();
    let del = || {
        Request::delete(format!("/direct:mira/media/{id}"))
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        call(&rig, del(), Some(access(true, false))).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&rig, del(), Some(access(true, false))).await.status(),
        StatusCode::NO_CONTENT,
        "a repeated removal is not an error"
    );
    let after = Store::new(rig.tmp.0.join("data"), 1 << 30)
        .used_bytes()
        .unwrap();
    assert!(after + PNG.len() as u64 <= used, "{after} vs {used}");
    let res = call(&rig, get(), Some(access(true, false))).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(res).await["code"], "media_not_found");
}

#[tokio::test]
async fn only_the_owner_reaches_attachments() {
    let rig = rig();
    let r = upload_png(&rig).await;
    let id = r["id"].as_str().unwrap();
    let get = Request::get(format!("/direct:mira/media/{id}"))
        .body(Body::empty())
        .unwrap();
    let res = call(&rig, get, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(res).await["code"], "media_denied");
    let res = call(&rig, post("direct:mira", PNG, "a.png", "image/png"), None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    // A signed-in person is not shown the captain's file of an agent that is not theirs; their own they keep.
    let guest = || Some(access(false, true));
    let get = |id: &str| {
        Request::get(format!("/direct:mira/media/{id}"))
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        call(&rig, get(id), guest()).await.status(),
        StatusCode::NOT_FOUND
    );
    let res = call(
        &rig,
        post("direct:mira", PNG, "b.png", "image/png"),
        guest(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let own = json_of(res).await["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&rig, get(&own), guest()).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_member_brings_files_to_their_own_agent_and_sees_no_other() {
    let rig = rig();
    let guest = || Some(access(false, true));
    let captains = json_of(
        call(
            &rig,
            post("direct:lev", PNG, "a.png", "image/png"),
            Some(access(true, false)),
        )
        .await,
    )
    .await;
    let captains = captains["id"].as_str().unwrap().to_owned();
    let res = call(&rig, post("direct:lev", PNG, "b.png", "image/png"), guest()).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let own = json_of(res).await["id"].as_str().unwrap().to_owned();
    let at = |id: &str| format!("/direct:lev/media/{id}");
    let get = |path: String| Request::get(path).body(Body::empty()).unwrap();
    let res = call(&rig, get(at(&own)), guest()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = call(&rig, get(at(&captains)), guest()).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = call(&rig, get("/direct:lev/media".to_owned()), guest()).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    // What their agent sent into the talk they open; the same from another's agent they do not.
    for (agent, status) in [("lev", StatusCode::OK), ("mira", StatusCode::NOT_FOUND)] {
        let to = Thread::parse(&format!("direct:{agent}")).unwrap();
        let from = Thread::parse("direct:lev").unwrap();
        let file = store::record(&rig.store, &from, &captains)
            .unwrap()
            .unwrap();
        let sent = refer(&rig.store, &from, &file, &to, 1, Some("passed")).unwrap();
        let path = format!("/direct:{agent}/media/{}", sent.id);
        assert_eq!(call(&rig, get(path), guest()).await.status(), status);
    }
    // A file another's agent passes to them in its talk they open, and nobody else does.
    let from = Thread::parse("direct:lev").unwrap();
    let file = store::record(&rig.store, &from, &captains)
        .unwrap()
        .unwrap();
    let talk = Thread::parse("direct:mira").unwrap();
    let made = refer(&rig.store, &from, &file, &talk, 1, Some("passed")).unwrap();
    let input =
        json!({ "agent": "mira", "file": made.id, "thread": "direct:mira", "person": "guest" });
    let handed = super::super::operations::hand(&rig.store, &input).unwrap();
    let path = format!("/direct:mira/media/{}", handed["id"].as_str().unwrap());
    let res = call(&rig, get(path.clone()), guest()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let mut third = access(false, true);
    third.user.as_mut().unwrap().id = "other".into();
    let res = call(&rig, get(path), Some(third)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let del = |id: &str| Request::delete(at(id)).body(Body::empty()).unwrap();
    let res = call(&rig, del(&captains), guest()).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let res = call(&rig, del(&own), guest()).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_member_reads_the_files_of_a_task_and_not_of_a_talk() {
    let rig = rig();
    let owner = || Some(access(true, false));
    let task = "meeting:task%2Ft1";
    let upload = || post(task, PNG, "a.png", "image/png");
    let kept = json_of(call(&rig, upload(), owner()).await).await;
    let kept = kept["id"].as_str().unwrap().to_owned();
    let draft = json_of(call(&rig, upload(), owner()).await).await;
    let draft = draft["id"].as_str().unwrap().to_owned();
    let keep = Request::post(format!("/{task}/media/{kept}/keep"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        call(&rig, keep, owner()).await.status(),
        StatusCode::NO_CONTENT
    );
    let get = |path: String| Request::get(path).body(Body::empty()).unwrap();
    for external in [false, true] {
        let member = || Some(access(false, external));
        let listed = call(&rig, get(format!("/{task}/media")), member()).await;
        assert_eq!(listed.status(), StatusCode::OK);
        let listed = json_of(listed).await;
        assert_eq!(listed["files"].as_array().unwrap().len(), 1);
        assert_eq!(listed["files"][0]["id"], kept.as_str());
        let res = call(&rig, get(format!("/{task}/media/{kept}")), member()).await;
        assert_eq!(res.status(), StatusCode::OK);
        let res = call(&rig, get(format!("/{task}/media/{draft}")), member()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let res = call(&rig, upload(), member()).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
    let talk = upload_png(&rig).await;
    let talk = talk["id"].as_str().unwrap();
    for (path, status) in [
        ("/direct:mira/media".to_owned(), StatusCode::FORBIDDEN),
        (format!("/direct:mira/media/{talk}"), StatusCode::NOT_FOUND),
    ] {
        let res = call(&rig, get(path), Some(access(false, false))).await;
        assert_eq!(res.status(), status);
    }
}

#[tokio::test]
async fn whoever_does_a_task_puts_their_own_file_on_it_and_nobody_else() {
    let rig = rig();
    let guest = || Some(access(false, true));
    let upload = |task: &str| post(task, PNG, "a.png", "image/png");
    let keep = |task: &str, id: &str| {
        Request::post(format!("/{task}/media/{id}/keep"))
            .body(Body::empty())
            .unwrap()
    };
    let (theirs, other) = ("meeting:task%2Ft2", "meeting:task%2Ft1");
    let sent = call(&rig, upload(theirs), guest()).await;
    assert_eq!(sent.status(), StatusCode::CREATED);
    let id = json_of(sent).await["id"].as_str().unwrap().to_owned();
    // The answer may be lost on its way: the same again is the same.
    for _ in 0..2 {
        let kept = call(&rig, keep(theirs, &id), guest()).await;
        assert_eq!(kept.status(), StatusCode::NO_CONTENT);
    }
    let list = Request::get(format!("/{theirs}/media"))
        .body(Body::empty())
        .unwrap();
    let listed = json_of(call(&rig, list, guest()).await).await;
    assert_eq!(listed["files"][0]["id"], id.as_str());
    // A draft of the captain's on it is not theirs to keep, and another task takes nothing from them.
    for (task, status) in [
        (theirs, StatusCode::NOT_FOUND),
        (other, StatusCode::FORBIDDEN),
    ] {
        let draft = json_of(call(&rig, upload(task), Some(access(true, false))).await).await;
        let draft = draft["id"].as_str().unwrap();
        assert_eq!(
            call(&rig, keep(task, draft), guest()).await.status(),
            status
        );
    }
    let refused = call(&rig, upload(other), guest()).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_attachment_of_one_conversation_is_not_found_in_another() {
    let rig = rig();
    let r = upload_png(&rig).await;
    let id = r["id"].as_str().unwrap();
    let res = call(
        &rig,
        Request::get(format!("/direct:lev/media/{id}"))
            .body(Body::empty())
            .unwrap(),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // A removal in the other conversation leaves it in place.
    call(
        &rig,
        Request::delete(format!("/direct:lev/media/{id}"))
            .body(Body::empty())
            .unwrap(),
        Some(access(true, false)),
    )
    .await;
    let res = call(
        &rig,
        Request::get(format!("/direct:mira/media/{id}"))
            .body(Body::empty())
            .unwrap(),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_bad_conversation_or_id_never_reaches_the_disk() {
    let rig = rig();
    for (thread, code, status) in [
        ("direct:..", "invalid_thread", StatusCode::BAD_REQUEST),
        (
            "direct:a%2F..%2Fb",
            "invalid_thread",
            StatusCode::BAD_REQUEST,
        ),
        ("dm:mira", "invalid_thread", StatusCode::BAD_REQUEST),
        ("direct:", "invalid_thread", StatusCode::BAD_REQUEST),
        ("group:ops", "media_denied", StatusCode::FORBIDDEN),
        ("direct:stranger", "media_denied", StatusCode::FORBIDDEN),
    ] {
        let res = call(
            &rig,
            post(thread, PNG, "a.png", "image/png"),
            Some(access(true, false)),
        )
        .await;
        assert_eq!(res.status(), status, "{thread}");
        assert_eq!(json_of(res).await["code"], code, "{thread}");
    }
    for id in [
        "../../state/project",
        "0123",
        "0123456789ABCDEF0123456789ABCDEF",
        "g123456789abcdef0123456789abcdef",
    ] {
        let res = call(
            &rig,
            Request::get(format!("/direct:mira/media/{id}"))
                .body(Body::empty())
                .unwrap(),
            Some(access(true, false)),
        )
        .await;
        assert!(
            matches!(
                res.status(),
                StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND
            ),
            "{id}: {}",
            res.status()
        );
    }
    let res = call(
        &rig,
        Request::get(format!(
            "/direct:mira/media/{}",
            "0123456789ABCDEF0123456789ABCDEF"
        ))
        .body(Body::empty())
        .unwrap(),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(json_of(res).await["code"], "invalid_media_id");
    assert!(
        !rig.tmp.0.join("data/message-media").exists(),
        "nothing was written"
    );
}

#[tokio::test]
async fn the_type_comes_from_the_bytes_and_markup_is_never_shown_inline() {
    let rig = rig();
    // An executable posing as a picture is taken as a file to download.
    let res = call(
        &rig,
        post(
            "direct:mira",
            b"MZ\x90\0\x03\0\0\0\x04\0",
            "cat.png",
            "image/png",
        ),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(json_of(res).await["type"], "application/octet-stream");
    // HTML and SVG declared as such are text, downloaded, never rendered.
    for (body, name, mime) in [
        (
            &b"<html><script>alert(1)</script></html>"[..],
            "x.html",
            "text/html",
        ),
        (
            &b"<svg xmlns='http://www.w3.org/2000/svg' onload='alert(1)'/>"[..],
            "x.svg",
            "image/svg+xml",
        ),
    ] {
        let res = call(
            &rig,
            post("direct:mira", body, name, mime),
            Some(access(true, false)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED);
        let r = json_of(res).await;
        assert_eq!(r["type"], "text/plain", "{name}");
        let res = call(
            &rig,
            Request::get(format!("/direct:mira/media/{}", r["id"].as_str().unwrap()))
                .body(Body::empty())
                .unwrap(),
            Some(access(true, false)),
        )
        .await;
        let h = res.headers();
        assert_eq!(h[header::CONTENT_TYPE], "text/plain; charset=utf-8");
        assert!(
            h[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .starts_with("attachment")
        );
    }
}

#[tokio::test]
async fn a_too_large_upload_says_why_and_keeps_nothing() {
    let rig = rig();
    let big = vec![0u8; MAX_BYTES + 1];
    let res = call(
        &rig,
        post("direct:mira", &big, "big.bin", "application/octet-stream"),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(res).await["code"], "media_too_large");
    let dir = rig.tmp.0.join("data/message-media/direct-mira");
    let files = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
    assert_eq!(files, 0, "a refused upload leaves no file");
}

#[tokio::test]
async fn a_video_is_served_by_ranges() {
    let rig = rig();
    let mut mp4 = b"\0\0\0\x18ftypisom\0\0\x02\0".to_vec();
    mp4.extend((0..1000u32).map(|i| (i % 251) as u8));
    let res = call(
        &rig,
        post("direct:mira", &mp4, "clip.mp4", "video/mp4"),
        Some(access(true, false)),
    )
    .await;
    let r = json_of(res).await;
    assert_eq!(r["type"], "video/mp4");
    let id = r["id"].as_str().unwrap();
    let ranged = |range: &str| {
        Request::get(format!("/direct:mira/media/{id}"))
            .header(header::RANGE, range)
            .body(Body::empty())
            .unwrap()
    };
    let res = call(&rig, ranged("bytes=10-19"), Some(access(true, false))).await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        res.headers()[header::CONTENT_RANGE],
        format!("bytes 10-19/{}", mp4.len())
    );
    assert_eq!(
        to_bytes(res.into_body(), 1 << 20).await.unwrap(),
        &mp4[10..20]
    );
    let res = call(&rig, ranged("bytes=-5"), Some(access(true, false))).await;
    assert_eq!(
        to_bytes(res.into_body(), 1 << 20).await.unwrap(),
        &mp4[mp4.len() - 5..]
    );
    let res = call(
        &rig,
        ranged(&format!("bytes={}-", mp4.len())),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        res.headers()[header::CONTENT_RANGE],
        format!("bytes */{}", mp4.len())
    );
}

#[test]
fn types_are_recognised_by_their_signatures() {
    let cases: &[(&[u8], &str, &str)] = &[
        (b"\xFF\xD8\xFF\xE0", "", "image/jpeg"),
        (b"GIF89a....", "", "image/gif"),
        (b"RIFF\0\0\0\0WEBPVP8 ", "", "image/webp"),
        (b"RIFF\0\0\0\0WAVEfmt ", "", "audio/wav"),
        (b"OggS\0\x02", "", "audio/ogg"),
        (
            b"\x1A\x45\xDF\xA3\x01",
            "audio/webm;codecs=opus",
            "audio/webm",
        ),
        (b"\x1A\x45\xDF\xA3\x01", "video/webm", "video/webm"),
        (b"\0\0\0\x20ftypM4A \0\0", "", "audio/mp4"),
        (b"\0\0\0\x14ftypqt  \0\0", "", "video/quicktime"),
        (b"ID3\x03\0", "", "audio/mpeg"),
        (b"%PDF-1.7", "", "application/pdf"),
    ];
    for (bytes, declared, want) in cases {
        assert_eq!(media::sniff(bytes, declared, "x"), *want, "{want}");
    }
    assert_eq!(media::sniff(b"a,b\n1,2", "", "t.csv"), "text/csv");
    assert_eq!(media::sniff(b"fn main() {}", "", "main.rs"), "text/plain");
    let other = "application/octet-stream";
    assert_eq!(media::sniff(b"\0\x01\x02bin", "", "x.bundle"), other);
    // Pictures in the MP4 container, 3GPP and a lone MPEG sync are just files.
    for brand in [&b"heic"[..], b"mif1", b"avif", b"3gp4"] {
        let mut b = b"\0\0\0\x18ftyp".to_vec();
        b.extend_from_slice(brand);
        b.extend_from_slice(b"\0\0\0\0");
        assert_eq!(media::sniff(&b, "image/heic", "x"), other);
    }
    assert_eq!(
        media::sniff(b"\0\0\0\x08moov\0\0", "", "old.mov"),
        "video/quicktime"
    );
    assert_eq!(
        media::sniff(b"\xFF\xFB\x90\x00garbage", "", "x"),
        other,
        "one header is not an MP3"
    );
    let mut mp3 = vec![0xFF, 0xFB, 0x90, 0x00];
    mp3.resize(417, 0);
    mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    assert_eq!(media::sniff(&mp3, "", "x"), "audio/mpeg");
    assert_eq!(media::clean_name("../../etc/passwd"), "passwd");
    assert_eq!(media::clean_name("C:\\Users\\x\\a.png"), "a.png");
    assert_eq!(media::clean_name("\u{0}..."), "file");
    let long = media::clean_name(&format!("{}.pdf", "о".repeat(200)));
    assert_eq!((long.chars().count(), long.ends_with("о.pdf")), (120, true));
    assert!(
        media::disposition("application/pdf", "отчёт \"1\".pdf")
            .starts_with("attachment; filename=\"")
    );
}

#[tokio::test]
async fn a_file_is_streamed_in_pieces_never_read_whole() {
    let rig = rig();
    let mut mp4 = b"\0\0\0\x18ftypisom\0\0\x02\0".to_vec();
    mp4.extend((0..(3 * store::CHUNK as u32 + 77)).map(|i| (i % 253) as u8));
    let res = call(
        &rig,
        post("direct:mira", &mp4, "clip.mp4", "video/mp4"),
        Some(access(true, false)),
    )
    .await;
    let id = json_of(res).await["id"].as_str().unwrap().to_owned();
    let res = call(
        &rig,
        Request::get(format!("/direct:mira/media/{id}"))
            .body(Body::empty())
            .unwrap(),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.headers()[header::CONTENT_LENGTH], mp4.len().to_string());
    use futures_util::StreamExt;
    let mut pieces = res.into_body().into_data_stream();
    let (mut got, mut count) = (Vec::new(), 0);
    while let Some(piece) = pieces.next().await {
        let piece = piece.unwrap();
        assert!(
            piece.len() <= store::CHUNK,
            "a piece of {} bytes",
            piece.len()
        );
        got.extend_from_slice(&piece);
        count += 1;
    }
    assert_eq!(got, mp4);
    assert!(count >= 4, "{count} pieces");
}

#[test]
fn an_upload_given_up_leaves_no_file_whether_the_write_ends_before_or_after() {
    let rig = rig();
    let folder = "message-media/direct-mira";
    let write = |id: &str| {
        let (blob, rec) = (format!("{folder}/{id}.bin"), format!("{folder}/{id}.json"));
        rig.store.write_blob(&blob, b"bytes").unwrap();
        rig.store
            .write_json(&rec, &serde_json::json!({"id": id}))
            .unwrap();
        (blob, rec)
    };
    let gone = |blob: &str| rig.store.open_blob(blob).unwrap().is_none();
    // The request goes away while the write runs: the writer removes it when it ends.
    let (blob, rec) = write("a1");
    let (pending, writer) = store::Pending::new(rig.store.clone(), blob.clone(), rec.clone());
    drop(pending);
    writer.finish(true);
    assert!(gone(&blob));
    // The write ended first, then the request went away: removed from the drop.
    let (blob, rec) = write("a2");
    let (pending, writer) = store::Pending::new(rig.store.clone(), blob.clone(), rec);
    writer.finish(true);
    drop(pending);
    for _ in 0..200 {
        if gone(&blob) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(gone(&blob));
    // An answer was given: the file stays.
    let (blob, rec) = write("a3");
    let (pending, writer) = store::Pending::new(rig.store.clone(), blob.clone(), rec);
    writer.finish(true);
    pending.keep();
    drop(pending);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(!gone(&blob));
}

#[tokio::test]
async fn a_sent_file_with_a_broken_record_is_not_removed() {
    let rig = rig();
    let id = upload_png(&rig).await["id"].as_str().unwrap().to_owned();
    let rec = format!("message-media/direct-mira/{id}.json");
    rig.store
        .write_json(&rec, &serde_json::json!({ "attachedTo": "letter-1" }))
        .unwrap();
    let delete = Request::delete(format!("/direct:mira/media/{id}"))
        .body(Body::empty())
        .unwrap();
    let res = call(&rig, delete, Some(access(true, false))).await;
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let blob = format!("message-media/direct-mira/{id}.bin");
    assert!(rig.store.open_blob(&blob).unwrap().is_some());
}

#[test]
fn bytes_a_stopped_server_left_without_a_record_are_removed_by_the_sweep() {
    let rig = rig();
    let thread = Thread::parse("direct:mira").unwrap();
    let (blob, _) = paths(&thread, &media::new_id());
    rig.store.write_blob(&blob, b"bytes").unwrap();
    assert_eq!(store::sweep_now(&rig.store, 1_000_000), 1);
    assert!(rig.store.open_blob(&blob).unwrap().is_none());
}

#[tokio::test]
async fn drafts_nobody_sent_are_removed_after_a_day_and_free_their_space() {
    let rig = rig();
    let draft = upload_png(&rig).await["id"].as_str().unwrap().to_owned();
    let sent = upload_png(&rig).await["id"].as_str().unwrap().to_owned();
    let rec = format!("message-media/direct-mira/{sent}.json");
    let mut v: serde_json::Value = rig.store.read_json(&rec).unwrap().unwrap();
    v["attachedTo"] = serde_json::json!("letter-1");
    rig.store.write_json(&rec, &v).unwrap();
    // Created at 1_000_000 ms by the rig's clock: not yet a day old.
    assert_eq!(
        store::sweep_now(&rig.store, 1_000_000 + store::DRAFT_TTL_MS - 1),
        0
    );
    let used = rig.store.used_bytes().unwrap();
    assert_eq!(
        store::sweep_now(&rig.store, 1_000_000 + store::DRAFT_TTL_MS),
        1
    );
    assert!(
        rig.store
            .open_blob(&format!("message-media/direct-mira/{draft}.bin"))
            .unwrap()
            .is_none()
    );
    assert!(
        rig.store
            .open_blob(&format!("message-media/direct-mira/{sent}.bin"))
            .unwrap()
            .is_some()
    );
    assert!(rig.store.used_bytes().unwrap() + PNG.len() as u64 <= used);
}

#[tokio::test]
async fn the_owner_still_opens_the_files_of_an_agent_who_left_but_sends_none_new() {
    let rig = rig();
    let id = upload_png(&rig).await["id"].as_str().unwrap().to_owned();
    // "stranger" is unknown to the rig, as an excluded agent is: no new file...
    let res = call(
        &rig,
        post("direct:stranger", PNG, "a.png", "image/png"),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    // ...while what is stored in a conversation is read by its record, not by a living agent.
    let src = rig.tmp.0.join("data/message-media/direct-mira");
    let dst = rig.tmp.0.join("data/message-media/direct-stranger");
    std::fs::create_dir_all(&dst).unwrap();
    std::fs::copy(src.join(format!("{id}.bin")), dst.join(format!("{id}.bin"))).unwrap();
    let mut v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(src.join(format!("{id}.json"))).unwrap()).unwrap();
    v["thread"] = serde_json::json!("direct:stranger");
    std::fs::write(
        dst.join(format!("{id}.json")),
        serde_json::to_vec(&v).unwrap(),
    )
    .unwrap();
    let res = call(
        &rig,
        Request::get(format!("/direct:stranger/media/{id}"))
            .body(Body::empty())
            .unwrap(),
        Some(access(true, false)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// The streamed answer reads the file the platform opened in pieces of at most `CHUNK` bytes,
/// stops at the asked length, and ends in an error, not a short answer, when the file is shorter.
#[tokio::test]
async fn a_streamed_file_goes_in_pieces_and_a_short_file_is_an_error() {
    use futures_util::StreamExt;
    let data: Vec<u8> = (0..(store::CHUNK * 2 + 10)).map(|i| i as u8).collect();

    let mut cursor = std::io::Cursor::new(data.clone());
    std::io::Seek::seek(&mut cursor, std::io::SeekFrom::Start(5)).unwrap();
    let mut pieces = store::stream(cursor, (store::CHUNK + 3) as u64).into_data_stream();
    let mut got = Vec::new();
    while let Some(piece) = pieces.next().await {
        let piece = piece.unwrap();
        assert!(piece.len() <= store::CHUNK);
        got.extend_from_slice(&piece);
    }
    assert_eq!(got, data[5..5 + store::CHUNK + 3]);

    let short = std::io::Cursor::new(vec![7u8; 10]);
    let res = to_bytes(store::stream(short, 11), 1 << 20).await;
    assert!(
        res.is_err(),
        "a file shorter than its record must not answer 200 with less"
    );
}

/// The sweep finds drafts through the platform's listing: a conversation folder that is a link
/// is not entered, so a due draft outside the slice is left alone while the real one goes.
#[cfg(unix)]
#[tokio::test]
async fn the_sweep_walks_only_real_folders_of_the_slice() {
    let rig = rig();
    let draft = upload_png(&rig).await["id"].as_str().unwrap().to_owned();
    let real = rig.store.data_dir().join("message-media/direct-mira");
    let outside = rig.tmp.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::copy(
        real.join(format!("{draft}.bin")),
        outside.join(format!("{draft}.bin")),
    )
    .unwrap();
    let mut rec: serde_json::Value =
        serde_json::from_slice(&std::fs::read(real.join(format!("{draft}.json"))).unwrap())
            .unwrap();
    rec["thread"] = serde_json::json!("direct:eve");
    std::fs::write(
        outside.join(format!("{draft}.json")),
        serde_json::to_vec(&rec).unwrap(),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        &outside,
        rig.store.data_dir().join("message-media/direct-eve"),
    )
    .unwrap();

    assert_eq!(
        store::sweep_now(&rig.store, 1_000_000 + store::DRAFT_TTL_MS),
        1,
        "only the real draft is due"
    );
    assert!(!real.join(format!("{draft}.bin")).exists());
    assert!(outside.join(format!("{draft}.bin")).exists());
    assert!(outside.join(format!("{draft}.json")).exists());
}

#[tokio::test]
async fn the_words_of_a_voice_message_are_read_beside_it_and_go_when_it_goes() {
    let rig = rig();
    let res = call(
        &rig,
        post("direct:mira", b"OggS voice", "voice.ogg", "audio/ogg"),
        Some(access(true, false)),
    )
    .await;
    let r = json_of(res).await;
    let id = r["id"].as_str().unwrap().to_owned();
    let uri = format!("/direct:mira/media/{id}/words");
    let ask = || Request::get(&uri).body(Body::empty()).unwrap();
    // Nothing is heard in a test: no words and none to come.
    let res = call(&rig, ask(), Some(access(true, false))).await;
    assert_eq!(
        json_of(res).await,
        serde_json::json!({ "text": null, "hearing": false })
    );

    let thread = Thread::parse("direct:mira").unwrap();
    let blob = paths(&thread, &id).0;
    // Another recording in the queue is no reason to ask about this one again; its own is.
    let other = speech::line_up(&paths(&thread, &"0".repeat(32)).0);
    let res = call(&rig, ask(), Some(access(true, false))).await;
    assert_eq!(json_of(res).await["hearing"], false);
    let own = speech::line_up(&blob);
    let res = call(&rig, ask(), Some(access(true, false))).await;
    assert_eq!(json_of(res).await["hearing"], true);
    drop((other, own));
    rig.store
        .write_blob(&speech::beside(&blob), b"Send the report.")
        .unwrap();
    let res = call(&rig, ask(), Some(access(true, false))).await;
    assert_eq!(json_of(res).await["text"], "Send the report.");

    // The record keeps them through a sweep; with the file gone they are swept too.
    store::sweep_now(&rig.store, 1_000_000);
    assert!(speech::words(&rig.store, &blob).is_some());
    store::sweep_now(&rig.store, 1_000_000 + store::DRAFT_TTL_MS);
    store::sweep_now(&rig.store, 1_000_000 + store::DRAFT_TTL_MS);
    assert!(speech::words(&rig.store, &blob).is_none());
}

#[tokio::test]
async fn a_recording_that_waited_is_in_the_queue_again_after_a_start() {
    let rig = rig();
    let blob = |id: &str| paths(&Thread::parse("direct:mira").unwrap(), &id.repeat(32)).0;
    let [waited, heard, deleted, fatal] = ["a", "b", "c", "d"].map(blob);
    for blob in [&waited, &heard, &deleted, &fatal] {
        rig.store.write_blob(blob, b"OggS voice").unwrap();
    }
    // Dropped without its turn: the memory of a server that stopped.
    drop(speech::enter(&rig.store, &waited));
    speech::take(&rig.store, speech::enter(&rig.store, &heard), |_| {
        Err("not heard".to_owned())
    });
    drop(speech::enter(&rig.store, &deleted));
    rig.store.remove(&deleted).unwrap();
    assert!(!speech::holds(&waited));

    let back = speech::restore(&rig.store);
    assert_eq!(back.len(), 1);
    assert!(speech::holds(&waited));
    for voice in back {
        speech::take(&rig.store, voice, |_| Ok(()));
    }

    // The server stops in the middle of one: it is heard once more, and after a second stop no more.
    let mut voice = speech::enter(&rig.store, &fatal);
    for again in [1, 0] {
        let mut left = serde_json::Value::Null;
        speech::take(&rig.store, voice, |_| {
            let written = rig.store.read_json("message-media/voices.json");
            left = written.unwrap().unwrap();
            Ok(())
        });
        // What a stop at that moment leaves on the disk.
        rig.store
            .write_json("message-media/voices.json", &left)
            .unwrap();
        let mut back = speech::restore(&rig.store);
        assert_eq!(back.len(), again);
        match back.pop() {
            Some(next) => voice = next,
            None => break,
        }
    }
}

#[tokio::test]
async fn a_recording_the_model_did_not_come_for_waits_until_it_came() {
    let rig = rig();
    let blob = |id: &str| paths(&Thread::parse("direct:mira").unwrap(), &id.repeat(32)).0;
    let [first, second, third] = ["1", "2", "3"].map(blob);
    for blob in [&first, &second, &third] {
        rig.store.write_blob(blob, b"OggS voice").unwrap();
    }
    let heard = std::cell::RefCell::new(Vec::new());
    let hear = |blob: &str| {
        heard.borrow_mut().push(blob.to_owned());
        Ok(())
    };
    let enter = |blob: &String| speech::enter(&rig.store, blob);
    // The model comes with the third one.
    let calls = std::cell::Cell::new(0);
    let ready = || {
        calls.set(calls.get() + 1);
        if calls.get() < 3 {
            return Err("no network".to_owned());
        }
        assert!(heard.borrow().is_empty());
        // One the model did not come for holds no letter.
        assert!(!speech::holds(&first));
        Ok(())
    };
    let voices = [&first, &second, &third].map(enter);
    speech::serve(&rig.store, voices, ready, hear);
    assert_eq!(*heard.borrow(), [third, first, second]);
    assert!(speech::restore(&rig.store).is_empty());
}

#[tokio::test]
async fn a_stop_while_the_model_comes_is_no_try_at_the_recording() {
    let rig = rig();
    let blob = paths(&Thread::parse("direct:mira").unwrap(), &"5".repeat(32)).0;
    rig.store.write_blob(&blob, b"OggS voice").unwrap();
    let mut voice = speech::enter(&rig.store, &blob);
    for _ in 0..3 {
        let left = std::cell::RefCell::new(serde_json::Value::Null);
        let ready = || {
            let written = rig.store.read_json("message-media/voices.json");
            *left.borrow_mut() = written.unwrap().unwrap();
            Err("stopped".to_owned())
        };
        speech::serve(&rig.store, [voice], ready, |_| Ok(()));
        // What a stop at that moment leaves on the disk.
        rig.store
            .write_json("message-media/voices.json", &left.into_inner())
            .unwrap();
        let mut back = speech::restore(&rig.store);
        assert_eq!(back.len(), 1);
        voice = back.pop().unwrap();
    }
}

#[tokio::test]
async fn a_recognition_that_panics_leaves_the_queue_and_the_thread_goes_on() {
    let rig = rig();
    let blob = paths(&Thread::parse("direct:mira").unwrap(), &"e".repeat(32)).0;
    rig.store.write_blob(&blob, b"OggS voice").unwrap();
    let voice = speech::enter(&rig.store, &blob);
    speech::take(&rig.store, voice, |_| panic!("broken recording"));
    assert!(!speech::holds(&blob));
    assert!(speech::restore(&rig.store).is_empty());
}
