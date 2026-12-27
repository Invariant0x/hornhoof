//! The real binary, not a stand-in: what the launcher writes to `access serve` reaches the server.
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

#[test]
fn access_serve_carries_its_input() {
    let dir = std::env::temp_dir().join(format!("hh-owner-stdin-{}", std::process::id()));
    let own = dir.join("private/computer-access");
    std::fs::create_dir_all(&own).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("{} key", listener.local_addr().unwrap());
    std::fs::write(own.join("serve"), address).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_app-server"))
        .args(["access", "serve"])
        .env("APP_DATA_DIR", dir.join("data"))
        .env("HORNHOOF_PRIVATE_DIR", dir.join("private"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (heard, hears) = mpsc::channel();
    std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        for line in BufReader::new(socket).lines().map_while(Result::ok) {
            let _ = heard.send(line);
        }
    });
    // The input stays open: the launcher's does as long as it helps.
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"hello\n").unwrap();
    let next = || hears.recv_timeout(Duration::from_secs(20));
    let got = (next(), next());
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(got, (Ok("key".into()), Ok("hello".into())));
}
