//! The helper against a made-up server: real commands in a folder of the test.
use super::*;
use std::io::{BufReader, PipeWriter};
use std::sync::atomic::{AtomicBool, Ordering};

const CONTRACT: &str = include_str!("../../../slices/shared/computer-access/contract/helper.json");

struct Server {
    to_helper: PipeWriter,
    from_helper: mpsc::Receiver<Value>,
    allowed: Arc<AtomicBool>,
    helper: std::thread::JoinHandle<bool>,
    home: PathBuf,
}

impl Server {
    fn new(name: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("hornhoof-access-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let (input, to_helper) = std::io::pipe().unwrap();
        let (said, output) = std::io::pipe().unwrap();
        let (lines, from_helper) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(said).lines().map_while(Result::ok) {
                let _ = lines.send(serde_json::from_str(&line).unwrap());
            }
        });
        let allowed = Arc::new(AtomicBool::new(true));
        let (may, folder) = (allowed.clone(), home.clone());
        let helper = std::thread::spawn(move || {
            talk(BufReader::new(input), output, &folder, &|| {
                may.load(Ordering::SeqCst)
            })
        });
        Self {
            to_helper,
            from_helper,
            allowed,
            helper,
            home,
        }
    }

    fn say(&mut self, line: Value) {
        writeln!(self.to_helper, "{line}").unwrap();
    }

    /// What the helper said about `id` up to its `done`: stdout, stderr and the end.
    fn answer(&self, id: &str) -> (String, String, Value) {
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        loop {
            let line = self
                .from_helper
                .recv_timeout(Duration::from_secs(20))
                .unwrap();
            if line["id"] != id {
                continue;
            }
            let text = |said: Vec<u8>| String::from_utf8_lossy(&said).into_owned();
            if line["t"] == "done" {
                return (text(output), text(errors), line);
            }
            let to = if line["err"] == true {
                &mut errors
            } else {
                &mut output
            };
            to.extend(BASE64.decode(line["data"].as_str().unwrap()).unwrap());
        }
    }
}

#[test]
fn the_lines_of_the_contract_are_carried_out() {
    let mut server = Server::new("contract");
    let hello = server
        .from_helper
        .recv_timeout(Duration::from_secs(20))
        .unwrap();
    assert_eq!(hello["t"], "hello");
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let example = &contract["examples"]["server"];
    server.say(example[0].clone());
    let (output, _, done) = server.answer("1");
    assert_eq!((output.as_str(), done["code"].as_i64()), ("hi\n", Some(0)));
    server.say(example[1].clone());
    server.say(example[2].clone());
    assert_eq!(server.answer("2").2["code"], 0);
    let written = std::fs::read_to_string(server.home.join("a")).unwrap();
    assert_eq!(written, "hi\n");
    server.say(json!({"t": "run", "id": "3", "command": "echo no >&2; exit 3"}));
    let (output, errors, done) = server.answer("3");
    assert_eq!((output.as_str(), errors.as_str()), ("", "no\n"));
    assert_eq!(done["code"], 3);
    server.say(example[5].clone());
    server.say(example[4].clone());
    assert!(server.helper.join().unwrap(), "the ship said off");
    std::fs::remove_dir_all(server.home).unwrap();
}

#[test]
fn a_command_cut_short_is_never_given_the_end_of_its_input() {
    let mut server = Server::new("cut");
    let command = "cat > c.part && mv c.part c";
    server.say(json!({"t": "run", "id": "1", "command": command, "stdin": true}));
    server.say(json!({"t": "in", "id": "1", "data": "aGkK", "more": true}));
    server.say(json!({"t": "stop", "id": "1"}));
    server.answer("1");
    assert!(!server.home.join("c").exists());
    server.allowed.store(false, Ordering::SeqCst);
    assert!(!server.helper.join().unwrap());
    std::fs::remove_dir_all(server.home).unwrap();
}

#[test]
fn stop_and_the_end_of_the_yes_end_the_whole_tree() {
    let mut server = Server::new("tree");
    let command = "sleep 60 & echo $!; wait";
    for id in ["1", "2"] {
        server.say(json!({"t": "run", "id": id, "command": command}));
    }
    let mut children = HashMap::new();
    while children.len() < 2 {
        let line = server
            .from_helper
            .recv_timeout(Duration::from_secs(20))
            .unwrap();
        if line["t"] == "out" {
            let said = BASE64.decode(line["data"].as_str().unwrap()).unwrap();
            let pid: u32 = String::from_utf8_lossy(&said).trim().parse().unwrap();
            children.insert(line["id"].as_str().unwrap().to_owned(), pid);
        }
    }
    let stands = |pid: u32| {
        let script = format!("kill -0 {pid} 2>/dev/null");
        let alive = Command::new("/bin/sh").args(["-c", &script]).status();
        alive.unwrap().success()
    };
    let gone = |pid| {
        (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            !stands(pid)
        })
    };
    server.say(json!({"t": "stop", "id": "1"}));
    server.answer("1");
    assert!(gone(children["1"]));
    assert!(stands(children["2"]));
    server.allowed.store(false, Ordering::SeqCst);
    assert!(!server.helper.join().unwrap());
    assert!(gone(children["2"]));
    std::fs::remove_dir_all(server.home).unwrap();
}
