// ---- A server and a computer joined to it, as the tests of what crosses between them take them ----

/// A server, a machine joined to it by the line (its transport is the server's `receive`), an agent the crew binds to it, and an app.
struct Afleet {
    server: Shared,
    app: Router,
    machine: Shared,
    sent: Kept,
    id: String,
    _roots: (Fixture, Fixture),
}
async fn afleet(port: Option<Port>) -> Afleet {
    let (server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &reads()),
    )
    .await;
    if let Some(port) = port {
        machine.set_port(port);
    }
    let id = machine.identity.id.clone();
    let crew = crew_source(&[("a1", Some(id.as_str()))]);
    server.set_crew(crew.clone());
    server.set_call_wait(std::time::Duration::from_secs(5));
    let app = routes(Some(server.clone()))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew));
    Afleet {
        server,
        app,
        machine,
        sent,
        id,
        _roots: (server_root, root),
    }
}
/// The machine's rounds, as its life does them, until this is dropped.
struct Rounds(tokio::task::JoinHandle<()>);
impl Drop for Rounds {
    fn drop(&mut self) {
        self.0.abort();
    }
}
fn rounds(af: &Afleet) -> Rounds {
    let machine = af.machine.clone();
    Rounds(tokio::spawn(async move {
        loop {
            let _ = machine.client_round().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }))
}
/// The commands the machine sent to the server, as the server read them.
fn sent_ops(af: &Afleet) -> Vec<String> {
    commands(&af.sent)
}
fn sent_with(af: &Afleet, op: &str) -> Vec<Value> {
    af.sent
        .lock()
        .unwrap()
        .iter()
        .map(|packet| packet["command"].clone())
        .filter(|command| command["op"] == op)
        .collect()
}
/// The machine says hello once (the server sees it online), then its rounds go on in the background.
async fn up(af: &Afleet) -> Rounds {
    assert_eq!(af.machine.client_round().await.unwrap(), 0);
    rounds(af)
}
/// The machine takes its order and answers it with this.
async fn answers(w: &Work, data: Value) {
    let order = next_order(&w.server, &w.machine).await;
    let id = order["order"].as_str().unwrap();
    let (status, told) = reply_to(&w.server, &w.machine, id, "ok", data).await;
    assert_eq!(status, 200, "{told}");
}
