//! A single writer owns the child. A connection is published only after the yard has a receipt.
use super::super::super::Dir;
use super::{Bodies, LINK, Link, Project, Result, SYNC, port, project, walk};
use app_core::{character, pause};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{ChildStdin, ChildStdout, Command},
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval, timeout},
};
use tokio_tungstenite::tungstenite::Message;

struct Pipe {
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    next: u64,
    /// The game mode the world was told: with it off the world stands as at the pause.
    game: bool,
}

impl Pipe {
    async fn send(&mut self, message: Value) -> Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        self.input
            .write_all(line.as_bytes())
            .await
            .map_err(|_| "send")
    }

    async fn receive(&mut self) -> Result<Value> {
        let line = self
            .output
            .next_line()
            .await
            .map_err(|_| "read")?
            .ok_or("closed")?;
        let frame: Value = serde_json::from_str(&line).map_err(|_| "format")?;
        if frame["v"] != 1 {
            return Err("protocol");
        }
        Ok(frame)
    }

    async fn up(&mut self, steps: mpsc::Sender<walk::Request>) -> Result<Link> {
        let frame = self.receive().await?;
        if frame["kind"] != "up" {
            return Err("startup");
        }
        let port = frame["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .ok_or("port")?;
        let key = frame["key"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("key")?
            .to_owned();
        let mut link = Link {
            ship: frame["ship"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or("ship")?
                .to_owned(),
            steps,
            port,
            key,
            version: String::new(),
        };
        let manifest: Value = port::get(&link, "version.json", "")
            .await
            .map_err(|_| "assets")?
            .json()
            .await
            .map_err(|_| "assets")?;
        if manifest["shape"] != "product" {
            return Err("package");
        }
        link.version = manifest["version"]
            .as_str()
            .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("version")?
            .to_owned();
        Ok(link)
    }

    async fn pause(&mut self) -> Result<()> {
        let on = pause::is_paused() || !self.game;
        self.send(json!({"v":1,"kind":"pause","on":on}))
            .await
    }

    async fn follow(&mut self, game: bool) -> Result<()> {
        if self.game == game {
            return Ok(());
        }
        self.game = game;
        self.pause().await
    }

    async fn install(&mut self, plan: &Value) -> Result<()> {
        self.next += 1;
        let id = format!("yard-{}", self.next);
        self.send(json!({"v":1,"kind":"plan","id":id,"rooms":plan["rooms"],"links":plan["links"]}))
            .await?;
        if self.receipt(&id).await?["ok"] != true {
            return Err("plan");
        }
        Ok(())
    }

    async fn walk(
        &mut self,
        link: &Link,
        request: &walk::Request,
        installed: &Value,
    ) -> Result<Value> {
        if !request.current() {
            return Err("This request is no longer current.");
        }
        self.next = walk::sequence(self.next)?;
        let id = format!("go-{}", self.next);
        self.send(request.envelope(&link.ship, self.next, &id))
            .await?;
        let frame = self.receipt(&id).await?;
        let receipt = walk::accepted(&frame, &id)?;
        if request.step.is_some() {
            return Ok(receipt);
        }
        if !request.current() {
            return Err("This request is no longer current.");
        }
        request.report(&frame["body"], installed)
    }

    async fn receipt(&mut self, id: &str) -> Result<Value> {
        loop {
            let frame = tokio::select! {
                _=SYNC.notified()=>{self.pause().await?;continue;}
                event=self.receive()=>event?,
            };
            if frame["kind"] == "took" && frame["re"] == id {
                return Ok(frame);
            }
        }
    }
}

const CREW: &str = "people.json";
const BODIES: &str = "bodies.json";

fn store(dir: &Dir, file: &str, what: &Value) -> Result<()> {
    dir.write(file, what.to_string().as_bytes(), 0o600)
        .map_err(|_| "roster")
}

/// The bodies given so far. A ship of an earlier version has them in the crew of its world alone.
pub(super) fn given(read: impl Fn(&str) -> Option<Value>) -> Bodies {
    let kept = read(BODIES).and_then(|all| serde_json::from_value(all).ok());
    kept.unwrap_or_else(|| {
        let crew = read(CREW).unwrap_or_default();
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let people = crew["people"].as_array().into_iter().flatten();
        people.filter_map(|p| Some((text(&p["id"])?, text(&p["body"])?))).collect()
    })
}

async fn read_project(before: Bodies) -> Result<Project> {
    tokio::task::spawn_blocking(move || project(&before))
        .await
        .map_err(|_| "project")?
}

async fn serve(dir: &Dir, mut pipe: Pipe, mut last: Project) -> Result<()> {
    let (sender, mut steps) = mpsc::channel(8);
    let link = timeout(Duration::from_secs(60), pipe.up(sender))
        .await
        .map_err(|_| "timeout")??;
    pipe.pause().await?;
    let (mut helm, initial) = apply(&mut pipe, &link, &last.plan).await?;
    let mut phase = initial["flight"]["phase"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let mut pending = false;
    LINK.send_replace(Ok(link.clone())).ok();
    let mut refresh = interval(Duration::from_secs(2));
    refresh.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _=SYNC.notified()=>pipe.pause().await?,
            _=refresh.tick()=>{
                let next=read_project(last.bodies.clone()).await?;
                pipe.follow(character::game()).await?;
                if last.bodies!=next.bodies {store(dir,BODIES,&json!(next.bodies))?;}
                if last.crew!=next.crew {store(dir,CREW,&next.crew)?;}
                if last.plan!=next.plan {
                    let (updated,hello)=apply(&mut pipe,&link,&next.plan).await?;
                    helm=updated;
                    phase=hello["flight"]["phase"].as_str().unwrap_or_default().to_string();
                    pending=false;
                }
                if !character::still(pause::is_paused()) && !pending && let Some(op)=change_phase(next.flying,&phase) {
                    let order=json!({"id":1,"kind":"command","command":{"do":op}});
                    helm.send(Message::Text(order.to_string().into())).await.map_err(|_|"helm")?;
                    pending=true;
                }
                last=next;
            }
            message=helm.next()=> {
                match message {
                    Some(Ok(Message::Text(s))) => update_helm(&s, &mut phase, &mut pending)?,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Err("live"),
                    _ => {}
                }
            }
            Some(request)=steps.recv()=>{
                let answer = timeout(walk::LIMIT, pipe.walk(&link, &request, &last.plan)).await;
                let _ = request.reply.send(answer.unwrap_or(Err("No receipt from the ship.")));
            }
            message=pipe.receive()=>{message?;}
        }
    }
}

fn update_helm(text: &str, phase: &mut String, pending: &mut bool) -> Result<()> {
    let event: Value = serde_json::from_str(text).map_err(|_| "live")?;
    if let Some(name) = event["slow"]["flight"]["phase"].as_str() {
        name.clone_into(phase);
        *pending = false;
    } else if event["kind"] == "answer" && event["ok"] == false {
        *pending = false;
    }
    Ok(())
}

pub(super) fn change_phase(flying: bool, phase: &str) -> Option<&'static str> {
    match (flying, phase) {
        (true, "docked") => Some("depart"),
        (false, "under-way") => Some("dock"),
        _ => None,
    }
}

async fn hello(socket: &mut port::Socket) -> Result<Value> {
    let Some(Ok(Message::Text(msg))) = socket.next().await else {
        return Err("hello");
    };
    let mut frame: Value = serde_json::from_str(&msg).map_err(|_| "hello")?;
    if frame["kind"] != "hello" {
        return Err("hello");
    }
    Ok(frame["slow"].take())
}

async fn attached(link: &Link) -> Result<(port::Socket, Value)> {
    let mut socket = port::open(link, true).await.map_err(|_| "live")?;
    let slow = hello(&mut socket).await?;
    Ok((socket, slow))
}

/// A plan is append-only. Never extend a save from a different ship before comparing it.
async fn apply(pipe: &mut Pipe, link: &Link, plan: &Value) -> Result<(port::Socket, Value)> {
    let mut initial = timeout(Duration::from_secs(6), attached(link))
        .await
        .map_err(|_| "timeout")??;
    check_rooms(&initial.1, plan, false)?;
    timeout(Duration::from_secs(10), pipe.install(plan))
        .await
        .map_err(|_| "timeout")??;
    if !plan["rooms"].as_array().is_some_and(Vec::is_empty) {
        initial = timeout(Duration::from_secs(6), attached(link))
            .await
            .map_err(|_| "timeout")??;
    }
    check_rooms(&initial.1, plan, true)?;
    Ok(initial)
}

pub(super) fn check_rooms(slow: &Value, plan: &Value, exact: bool) -> Result<()> {
    use std::collections::BTreeSet;
    let mut wanted = BTreeSet::from([1_u64]);
    let ids = |rooms: &Value| -> Vec<u64> {
        rooms
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["id"].as_u64())
            .collect()
    };
    wanted.extend(ids(&plan["rooms"]));
    let mut built: BTreeSet<_> = slow["rooms"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .collect();
    built.extend(ids(&slow["modules"]["rooms"]));
    if built.contains(&1) && built.is_subset(&wanted) && (!exact || built == wanted) {
        Ok(())
    } else {
        Err("saved_plan")
    }
}

pub(super) async fn run(root: &Path, stop: &mut watch::Receiver<bool>) -> Result<()> {
    if !root.is_absolute() {
        return Err("package");
    }
    let granted = super::super::super::resources();
    let dir = granted.dir("scene").map_err(|_| "folder")?;
    let node = granted
        .program(None, &["node"])
        .map_err(|_| "node")?
        .ok_or("node")?;
    let before = given(|file| serde_json::from_slice(&dir.read(file).ok()?).ok());
    let first = read_project(before).await?;
    store(&dir, BODIES, &json!(first.bodies))?;
    store(&dir, CREW, &first.crew)?;
    let state = dir.sub_create("state", 0o700).map_err(|_| "save")?;
    let mut child = Command::new(node)
        .arg(root.join("host.mjs"))
        .arg("--app")
        .arg(root.join("app"))
        .arg("--crew")
        .arg(dir.join(CREW).map_err(|_| "roster")?)
        .arg("--save")
        .arg(state.path())
        .args(["--port", "0", "--letters"])
        .current_dir(dir.path())
        .env_clear()
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "launch")?;
    let pipe = Pipe {
        input: child.stdin.take().ok_or("pipe")?,
        output: BufReader::new(child.stdout.take().ok_or("pipe")?).lines(),
        next: 0,
        game: character::game(),
    };
    let result = tokio::select! {
        _=stop.changed()=>Ok(()),
        result=serve(&dir,pipe,first)=>result,
    };
    // Dropping the pipe closes stdin. The package saves the clock and bodies before exit: a second on a free
    // computer, five and more on a busy one.
    LINK.send_replace(Err("offline")).ok();
    match timeout(Duration::from_secs(20), child.wait()).await {
        Ok(Ok(status)) if status.success() => result,
        Ok(_) => {
            eprintln!("Ship process did not confirm a clean save");
            result.and(Err("save"))
        }
        Err(_) => {
            let _ = child.kill().await;
            eprintln!("Ship process exceeded the shutdown deadline");
            result.and(Err("timeout"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_change_of_the_record_alone_stops_the_world_and_lets_it_go() {
        // What is sent comes back: the world here only repeats.
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut pipe = Pipe {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()).lines(),
            next: 0,
            game: true,
        };
        pipe.follow(true).await.unwrap();
        pipe.follow(false).await.unwrap();
        assert_eq!(pipe.receive().await.unwrap()["on"], true);
        pipe.follow(true).await.unwrap();
        assert_eq!(pipe.receive().await.unwrap()["on"], pause::is_paused());
    }
}
