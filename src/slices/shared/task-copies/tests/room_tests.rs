//! F08, the room at the limit of space: `make_room` removes the copies of finished tasks, the oldest first, and only
//! where nothing is lost. Each prohibition is asked with a copy that only it keeps, beside a newer one that may go:
//! the first stays with every file, the second goes.
use super::super::copies::Check;
use super::super::room::{Paused, follow, make_room};
use super::*;
use app_platform::storage::OverLimit;
use std::path::PathBuf;
use tokio::sync::watch;

const HOUR_MS: u64 = 60 * 60 * 1000;
/// The clock of a room when it is made.
const NOW: u64 = 1_700_000_000_000;
/// The signature a `CACHEDIR.TAG` of build output begins with.
const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n";

struct Room {
    rig: Rig,
    deps: Deps,
    now: Arc<AtomicU64>,
    /// The board as `make_room` reads it; `None`: it cannot be read.
    board: Arc<Mutex<Option<Value>>>,
}

fn board_of(tasks: &[(&str, &str)]) -> Value {
    let items: Vec<Value> = tasks
        .iter()
        .map(|(id, status)| json!({ "id": id, "status": status }))
        .collect();
    json!({ "items": items })
}

fn never() -> Paused {
    Arc::new(|| false)
}

/// Every file under `dir` with its bytes, by name.
fn snapshot(dir: &FsPath) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<(PathBuf, Vec<u8>)> = files_under(dir)
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    files.sort();
    files
}

impl Room {
    /// Copies of the tasks given, each prepared and recorded at the time given; every task is `done`.
    fn new(name: &str, tasks: &[(&str, u64)]) -> Self {
        let rig = Rig::new(name);
        let now = Arc::new(AtomicU64::new(NOW));
        let done: Vec<(&str, &str)> = tasks.iter().map(|(id, _)| (*id, "done")).collect();
        let board = Arc::new(Mutex::new(Some(board_of(&done))));
        let mut deps = rig.deps.clone();
        let clock = now.clone();
        deps.clock = Arc::new(move || clock.load(Ordering::SeqCst));
        let read = board.clone();
        deps.board = Arc::new(move || read.lock().unwrap().clone());
        let store = (deps.store)().unwrap();
        let mut data = Copies::default();
        for (id, at) in tasks {
            let target = rig.world.target(id);
            if *id != "t1" {
                rig.others.lock().unwrap().push(target.clone());
            }
            rig.world.place.prepare(&target).unwrap();
            let mut record = entry(&target);
            record.prepared_at = *at;
            data.copies.insert((*id).to_owned(), record);
        }
        assert!(save(&store, &mut data).is_ok());
        Self {
            rig,
            deps,
            now,
            board,
        }
    }

    /// Two copies: `t1`, the older, which a test forbids, and `t2`, which may go.
    fn pair(name: &str) -> Self {
        Self::new(name, &[("t1", 100), ("t2", 200)])
    }

    fn copy(&self, id: &str) -> PathBuf {
        self.rig.world.place.root().join("copies").join(id)
    }

    fn here(&self, id: &str) -> bool {
        self.copy(id).exists()
    }

    /// The bytes of the copy's files, its `.git` included.
    fn size(&self, id: &str) -> u64 {
        snapshot(&self.copy(id))
            .iter()
            .map(|(_, bytes)| u64::try_from(bytes.len()).unwrap())
            .sum()
    }

    fn record(&self, id: &str) -> Entry {
        let store = (self.deps.store)().unwrap();
        load(&store).ok().unwrap().copies[id].clone()
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Entry)) {
        let store = (self.deps.store)().unwrap();
        let mut data = load(&store).ok().unwrap();
        change(data.copies.get_mut(id).unwrap());
        assert!(save(&store, &mut data).is_ok());
    }

    async fn make(&self, need: u64) -> u64 {
        make_room(&self.deps, need, true, never(), &mut BTreeMap::new()).await
    }

    /// Asked for all there is, `t2` goes and `t1` stays as it was, its record too.
    async fn only_the_other_goes(&self) {
        let before = snapshot(&self.copy("t1"));
        self.make(u64::MAX).await;
        assert!(self.here("t1"), "the forbidden copy was removed");
        assert_eq!(snapshot(&self.copy("t1")), before);
        assert_eq!(self.record("t1").removed_at, None);
        assert!(!self.here("t2"), "the copy that may go stays");
        assert_eq!(self.record("t2").removed_at, Some(NOW));
    }
}

fn mark(commit: &str, at: u64) -> Mark {
    Mark {
        commit: commit.to_owned(),
        at,
    }
}

// ── Which copy goes, and how many ────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn the_copy_left_alone_the_longest_goes_first() {
    // The ages run against the order of the ids.
    let room = Room::new("room-order", &[("t1", 300), ("t2", 100), ("t3", 200)]);
    let size = room.size("t2");
    assert_eq!(room.make(1).await, size);
    assert!(room.here("t1") && !room.here("t2") && room.here("t3"));
}

#[tokio::test]
async fn the_age_is_the_latest_of_preparing_check_integration_and_send() {
    for step in ["check", "integrated", "sent"] {
        let room = Room::new(&format!("room-age-{step}"), &[("t1", 100), ("t2", 200)]);
        let head = room.rig.world.mirror_ref("refs/heads/task-t1");
        room.change("t1", |e| match step {
            "check" => {
                e.check = Some(Checked {
                    check: Check {
                        head: head.clone(),
                        passed: true,
                        items: Vec::new(),
                    },
                    at: 500,
                });
            }
            "integrated" => {
                e.integrated = Some(mark(&head, 500));
                e.sent = Some(mark(&head, 50));
            }
            _ => {
                e.integrated = Some(mark(&head, 50));
                e.sent = Some(mark(&head, 500));
            }
        });
        room.make(1).await;
        assert!(room.here("t1") && !room.here("t2"), "{step}");
    }
}

#[tokio::test]
async fn copies_of_one_age_go_by_their_ids() {
    let room = Room::new("room-tie", &[("t2", 100), ("t1", 100)]);
    room.make(1).await;
    assert!(!room.here("t1") && room.here("t2"));
}

#[tokio::test]
async fn it_stops_when_as_much_is_free_as_was_asked_for() {
    let room = Room::new("room-enough", &[("t1", 100), ("t2", 200), ("t3", 300)]);
    let (first, second) = (room.size("t1"), room.size("t2"));
    assert_eq!(room.make(first + 1).await, first + second);
    assert!(!room.here("t1") && !room.here("t2") && room.here("t3"));
}

#[tokio::test]
async fn with_a_measure_that_is_not_complete_one_copy_goes_at_most() {
    let room = Room::new("room-incomplete", &[("t1", 100), ("t2", 200), ("t3", 300)]);
    make_room(&room.deps, u64::MAX, false, never(), &mut BTreeMap::new()).await;
    assert!(!room.here("t1") && room.here("t2") && room.here("t3"));
}

#[tokio::test]
async fn a_refused_copy_is_not_the_one_of_an_incomplete_measure() {
    let room = Room::new(
        "room-incomplete-refused",
        &[("t1", 100), ("t2", 200), ("t3", 300)],
    );
    write(&room.copy("t1").join("notes.txt"), "not handed in\n");
    make_room(&room.deps, u64::MAX, false, never(), &mut BTreeMap::new()).await;
    assert!(room.here("t1") && !room.here("t2") && room.here("t3"));
}

#[tokio::test]
async fn nothing_is_removed_when_nothing_is_asked_for() {
    let room = Room::pair("room-none");
    assert_eq!(room.make(0).await, 0);
    assert!(room.here("t1") && room.here("t2"));
}

#[tokio::test]
async fn a_copy_that_was_refused_is_left_alone_for_an_hour() {
    let room = Room::pair("room-put-off");
    let extra = room.copy("t1").join("notes.txt");
    write(&extra, "not handed in\n");
    let mut put_off = BTreeMap::new();
    make_room(&room.deps, u64::MAX, true, never(), &mut put_off).await;
    assert!(room.here("t1") && !room.here("t2"));
    // Nothing keeps it any more, and it is still not looked at within the hour.
    std::fs::remove_file(&extra).unwrap();
    room.now.store(NOW + HOUR_MS - 1, Ordering::SeqCst);
    assert_eq!(
        make_room(&room.deps, u64::MAX, true, never(), &mut put_off).await,
        0
    );
    assert!(room.here("t1"));
    room.now.store(NOW + HOUR_MS, Ordering::SeqCst);
    make_room(&room.deps, u64::MAX, true, never(), &mut put_off).await;
    assert!(!room.here("t1"));
}

// ── 1: only the copy of a task that is finished ──────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_task_that_is_not_finished_keeps_its_copy() {
    for status in ["pending", "active", "blocked", "handed-off"] {
        let room = Room::pair(&format!("room-status-{status}"));
        *room.board.lock().unwrap() = Some(board_of(&[("t1", status), ("t2", "cancelled")]));
        room.only_the_other_goes().await;
    }
}

#[tokio::test]
async fn a_task_that_is_not_on_the_board_keeps_its_copy() {
    let room = Room::pair("room-unlisted");
    *room.board.lock().unwrap() = Some(board_of(&[("t2", "done")]));
    room.only_the_other_goes().await;
}

#[tokio::test]
async fn with_a_board_that_cannot_be_read_every_copy_stays() {
    let room = Room::pair("room-no-board");
    *room.board.lock().unwrap() = None;
    assert_eq!(room.make(u64::MAX).await, 0);
    assert!(room.here("t1") && room.here("t2"));
}

// ── 2: nothing while the company is paused ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_pause_is_asked_before_each_copy() {
    let room = Room::pair("room-pause");
    let paused: Paused = Arc::new(|| true);
    assert_eq!(
        make_room(&room.deps, u64::MAX, true, paused, &mut BTreeMap::new()).await,
        0
    );
    assert!(room.here("t1") && room.here("t2"));
    // The pause comes after the first copy.
    let asked = Arc::new(AtomicUsize::new(0));
    let paused: Paused = Arc::new(move || asked.fetch_add(1, Ordering::SeqCst) > 0);
    make_room(&room.deps, u64::MAX, true, paused, &mut BTreeMap::new()).await;
    assert!(!room.here("t1") && room.here("t2"));
}

// ── 3: what is in the base here and not yet in the repository ────────────────────────────────────────────────

#[tokio::test]
async fn a_copy_integrated_and_not_sent_stays() {
    let room = Room::pair("room-not-sent");
    let head = room.rig.world.mirror_ref("refs/heads/task-t1");
    room.change("t1", |e| e.integrated = Some(mark(&head, 100)));
    room.change("t2", |e| {
        e.integrated = Some(mark(&head, 200));
        e.sent = Some(mark(&head, 200));
    });
    room.only_the_other_goes().await;
}

// ── 4: a machine's work that is kept and not taken ───────────────────────────────────────────────────────────

#[tokio::test]
async fn a_task_with_a_kept_bundle_keeps_its_copy() {
    let room = Room::pair("room-kept");
    let kept = room
        .rig
        .world
        .place
        .root()
        .join("kept/t1")
        .join("0".repeat(32));
    write(&kept.join("task-t1.bundle"), "a bundle\n");
    room.only_the_other_goes().await;
}

#[tokio::test]
async fn a_task_whose_kept_bundles_cannot_be_read_keeps_its_copy() {
    let room = Room::pair("room-kept-unread");
    write(&room.rig.world.place.root().join("kept/t1"), "no folder\n");
    room.only_the_other_goes().await;
}

// ── 5: the project's checks in progress ──────────────────────────────────────────────────────────────────────

fn run_file(task: &str, expires_at: u64, result: Option<&str>) -> Value {
    json!({
        "taskId": task, "seq": 1, "run": "r", "round": 1, "commit": "c", "baseHead": "b", "head": "h",
        "image": "i", "argv": ["test"], "timeout": 60, "issuedAt": 1, "expiresAt": expires_at,
        "result": result,
    })
}

fn write_run(room: &Room, task: &str, file: &Value) {
    let store = (room.deps.store)().unwrap();
    store.write_json(&check_run::run_path(task), file).unwrap();
}

#[tokio::test]
async fn a_copy_whose_checks_are_running_stays() {
    // Beside it: a run that is over by its result, and one that is over by its time.
    for (name, other) in [
        ("finished", run_file("t2", NOW + 1, Some("passed"))),
        ("expired", run_file("t2", NOW, None)),
    ] {
        let room = Room::pair(&format!("room-checks-{name}"));
        write_run(&room, "t1", &run_file("t1", NOW + 1, None));
        write_run(&room, "t2", &other);
        room.only_the_other_goes().await;
    }
}

#[tokio::test]
async fn a_copy_whose_file_of_checks_cannot_be_read_stays() {
    let room = Room::pair("room-checks-unread");
    write_run(&room, "t1", &json!("spoiled"));
    room.only_the_other_goes().await;
}

// ── 6: the repository the department allows ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_repository_that_is_refused_or_is_another_now_keeps_the_copy() {
    for refused in [true, false] {
        let mut room = Room::pair(&format!("room-repository-{refused}"));
        let asked_as_owner = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (seen, resolve) = (asked_as_owner.clone(), room.deps.resolve.clone());
        room.deps.resolve = Arc::new(move |who: &Principal, task: &str| {
            if who.owner {
                seen.store(true, Ordering::SeqCst);
            }
            resolve(who, task)
        });
        {
            let mut target = room.rig.target.lock().unwrap();
            if refused {
                *target = None;
            } else {
                target.as_mut().unwrap().base = "develop".into();
            }
        }
        room.only_the_other_goes().await;
        assert!(
            !asked_as_owner.load(Ordering::SeqCst),
            "the owner's rights were taken"
        );
    }
}

// ── 7 and 8: what `remove_entry` already refuses ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_copy_with_a_turn_running_stays() {
    let room = Room::pair("room-turn");
    room.change("t1", |e| {
        e.turns.push(TurnMark {
            started_at: 1,
            by: "mira".into(),
            boot: boot().to_owned(),
            token: "a".repeat(32),
        });
    });
    room.only_the_other_goes().await;
}

#[tokio::test]
async fn a_copy_with_commits_that_are_not_integrated_stays() {
    let room = Room::pair("room-unmerged");
    commit(&room.copy("t1"), "work.txt", "work\n", "Work");
    hand_in(&room.rig.world, &room.rig.world.target("t1"));
    room.only_the_other_goes().await;
}

#[tokio::test]
async fn a_copy_that_holds_what_the_mirror_does_not_stays() {
    let room = Room::pair("room-uncommitted");
    write(&room.copy("t1").join("notes.txt"), "not handed in\n");
    room.only_the_other_goes().await;
}

#[tokio::test]
async fn a_copy_made_by_an_earlier_version_stays() {
    let room = Room::pair("room-outdated");
    copy_made_before(&room.rig.world, &room.rig.world.target("t1"));
    room.only_the_other_goes().await;
}

// ── 9 and 10: files that no commit holds ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_file_hidden_by_gitignore_outside_build_output_keeps_the_copy() {
    let room = Room::pair("room-secret");
    write(&room.copy("t1").join("secret.env"), "KEY=1\n");
    room.only_the_other_goes().await;
}

#[tokio::test]
async fn a_file_in_a_folder_that_does_not_come_back_by_itself_keeps_the_copy() {
    let room = Room::pair("room-folders");
    for folder in [
        "dist",
        "build",
        "out",
        "coverage",
        ".cache",
        ".venv",
        "venv",
        ".DS_Store",
    ] {
        let dir = room.copy("t1").join(folder);
        write(&dir.join("kept.txt"), "made by hand\n");
        room.make(u64::MAX).await;
        assert!(room.here("t1"), "{folder}");
        assert!(dir.join("kept.txt").is_file(), "{folder}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    assert!(!room.here("t2"));
    // With none of them it goes: each folder alone kept it.
    room.make(u64::MAX).await;
    assert!(!room.here("t1"));
}

#[tokio::test]
async fn the_folders_of_the_short_list_are_let_go_with_the_copy() {
    let room = Room::new("room-short-list", &[("t1", 100)]);
    for folder in [
        "node_modules",
        ".next",
        ".nuxt",
        ".turbo",
        ".parcel-cache",
        ".gradle",
        "__pycache__",
        ".pytest_cache",
    ] {
        write(&room.copy("t1").join(folder).join("made.bin"), "made\n");
    }
    write(&room.copy("t1").join("target/CACHEDIR.TAG"), TAG);
    write(&room.copy("t1").join("target/debug/app"), "made\n");
    let size = room.size("t1");
    assert_eq!(room.make(u64::MAX).await, size);
    assert!(!room.here("t1"));
}

#[tokio::test]
async fn target_goes_only_with_the_tag_of_a_cache_as_a_plain_file() {
    for tag in ["none", "foreign", "link"] {
        let room = Room::pair(&format!("room-target-{tag}"));
        let target = room.copy("t1").join("target");
        write(&target.join("app"), "made\n");
        match tag {
            "foreign" => write(&target.join("CACHEDIR.TAG"), "Signature: 0123\n"),
            "link" => {
                let elsewhere = room.rig.world.dir.join("tag");
                write(&elsewhere, TAG);
                std::os::unix::fs::symlink(&elsewhere, target.join("CACHEDIR.TAG")).unwrap();
            }
            _ => {}
        }
        room.make(u64::MAX).await;
        assert!(room.here("t1"), "{tag}");
        assert!(target.join("app").is_file(), "{tag}");
        assert!(!room.here("t2"), "{tag}");
    }
}

// ── 11 and 12: what the mirror holds, not what the record says ───────────────────────────────────────────────

impl Room {
    /// A commit of `file` in the task's copy, taken by the server. Returns the new head.
    fn hands_in(&self, id: &str, file: &str) -> String {
        commit(&self.copy(id), file, "work\n", "Work");
        hand_in(&self.rig.world, &self.rig.world.target(id))
    }

    /// The task's head checked and merged into the mirror's base.
    fn merges(&self, id: &str) -> String {
        let target = self.rig.world.target(id);
        let check = self.rig.world.place.check(&target).unwrap();
        self.rig
            .world
            .place
            .integrate(&target, Some(&check))
            .unwrap()
    }

    /// `merge` sent to the repository for real.
    fn sends(&self, id: &str, merge: &str) {
        let target = self.rig.world.target(id);
        assert_eq!(
            self.rig.world.place.send(&target, merge).unwrap(),
            Sent::Pushed
        );
    }

    /// The record's marks of the merge and of the send.
    fn marked(&self, id: &str, integrated: &str, sent: &str) {
        self.change(id, |e| {
            e.integrated = Some(mark(integrated, 100));
            e.sent = Some(mark(sent, 100));
        });
    }

    fn mirror(&self) -> PathBuf {
        self.rig.world.place.root().join("mirrors/dept-1/shop.git")
    }

    /// The owner removes the copy the room left, as ever.
    async fn the_owner_removes(&self, id: &str) {
        let (status, body) = self
            .rig
            .call(Method::DELETE, &format!("/{id}"), Some(access(true, false)))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!self.here(id));
    }
}

#[tokio::test]
async fn a_task_opened_again_keeps_its_copy_while_the_later_work_is_not_in_the_repository() {
    let room = Room::pair("room-later-work");
    room.hands_in("t1", "one.txt");
    room.hands_in("t2", "two.txt");
    let first = room.merges("t1");
    room.sends("t1", &first);
    let other = room.merges("t2");
    room.sends("t2", &other);
    room.marked("t2", &other, &other);
    // The task is opened again: its copy goes on from the base as it is now.
    let mirror = room.mirror();
    sh(
        &room.copy("t1"),
        &["fetch", "-q", mirror.to_str().unwrap(), "main"],
    );
    sh(
        &room.copy("t1"),
        &["merge", "-q", "--ff-only", "FETCH_HEAD"],
    );
    room.hands_in("t1", "three.txt");
    let later = room.merges("t1");
    // The send's mark is still the first merge's.
    room.marked("t1", &later, &first);
    room.only_the_other_goes().await;
    room.the_owner_removes("t1").await;
}

#[tokio::test]
async fn a_merge_the_record_does_not_know_of_keeps_the_copy() {
    let room = Room::pair("room-unrecorded");
    room.hands_in("t1", "one.txt");
    room.hands_in("t2", "two.txt");
    let other = room.merges("t2");
    room.sends("t2", &other);
    room.marked("t2", &other, &other);
    // Merged here, neither recorded nor sent.
    room.merges("t1");
    room.only_the_other_goes().await;
    room.the_owner_removes("t1").await;
}

#[tokio::test]
async fn a_commit_the_clone_names_and_no_ref_of_the_mirror_reaches_keeps_the_copy() {
    let room = Room::pair("room-rewritten");
    let first = room.hands_in("t1", "one.txt");
    write(&room.copy("t1").join("one.txt"), "work, said better\n");
    sh(
        &room.copy("t1"),
        &["commit", "-q", "-a", "--amend", "--no-edit"],
    );
    hand_in(&room.rig.world, &room.rig.world.target("t1"));
    // Beside it the same story with nothing rewritten.
    room.hands_in("t2", "two.txt");
    room.hands_in("t2", "three.txt");
    for id in ["t1", "t2"] {
        let merge = room.merges(id);
        room.sends(id, &merge);
        room.marked(id, &merge, &merge);
    }
    // The mirror still has the commit the amend left behind.
    sh(&room.mirror(), &["cat-file", "-e", &first]);
    room.only_the_other_goes().await;
    room.the_owner_removes("t1").await;
}

// ── What stays after, and the captain's own removal ──────────────────────────────────────────────────────────

#[tokio::test]
async fn a_copy_removed_for_room_says_why() {
    let room = Room::new("room-why", &[("t1", 100)]);
    room.make(u64::MAX).await;
    assert_eq!(room.record("t1").removed_why, Some(Why::Space));
    let (status, body) = room
        .rig
        .call(Method::GET, "/", Some(access(true, false)))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["copies"][0]["removedWhy"], "space");
}

#[test]
fn a_record_written_before_the_reason_of_removal_is_read() {
    let old = json!({
        "taskId": "t1", "departmentId": "dept-1", "repositoryId": "repo-1", "url": "u",
        "base": "main", "folder": "shop", "branch": "task-t1", "preparedAt": 1, "removedAt": 2,
    });
    let record: Entry = serde_json::from_value(old).unwrap();
    assert_eq!((record.removed_at, record.removed_why), (Some(2), None));
    assert!(json!(record).get("removedWhy").is_none());
}

// ── The task's branch in the repository lets an unfinished task's copy go ──────────────────────────────────────

impl Room {
    /// The tasks are under way, not finished.
    fn under_way(&self, ids: &[&str]) {
        let tasks: Vec<(&str, &str)> = ids.iter().map(|id| (*id, "assigned")).collect();
        *self.board.lock().unwrap() = Some(board_of(&tasks));
    }

    fn push(&self, id: &str) {
        self.rig.world.place.push_task(&self.rig.world.target(id));
    }
}

#[tokio::test]
async fn an_unfinished_copy_goes_once_its_branch_is_in_the_repository_and_is_taken_again() {
    let room = Room::new("room-pushed", &[("t1", 100)]);
    let head = room.hands_in("t1", "one.txt");
    room.under_way(&["t1"]);
    // Not in the repository yet: it stays.
    room.make(u64::MAX).await;
    assert!(room.here("t1"));
    room.push("t1");
    assert_eq!(sh(&room.rig.world.remote, &["rev-parse", "task-t1"]), head);
    room.make(u64::MAX).await;
    assert!(
        !room.here("t1"),
        "a copy whose branch is in the repository stays"
    );
    assert_eq!(sh(&room.mirror(), &["rev-parse", "task-t1"]), head);

    let store = (room.deps.store)().unwrap();
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    assert_eq!(
        prepare_for(
            &store,
            &room.rig.world.place,
            &*room.deps.resolve,
            &ready_turn(),
            &mira,
            "t1",
            NOW,
        ),
        Ok(())
    );
    assert_eq!(sh(&room.copy("t1"), &["rev-parse", "HEAD"]), head);
    assert_eq!(room.record("t1").removed_at, None);
    assert_eq!(room.record("t1").removed_why, None);
}

#[tokio::test]
async fn an_unfinished_copy_that_is_not_clean_or_is_ahead_of_the_repository_stays() {
    for case in ["dirty", "ahead", "diverged", "unhanded", "unreachable"] {
        let room = Room::new(&format!("room-pushed-{case}"), &[("t1", 100)]);
        room.hands_in("t1", "one.txt");
        room.under_way(&["t1"]);
        if case == "diverged" {
            // The remote's branch of this name holds other work: nothing is forced over it.
            sh(
                &room.rig.world.other,
                &["push", "-q", "origin", "main:task-t1"],
            );
            let theirs = commit(&room.rig.world.other, "theirs.txt", "theirs\n", "Theirs");
            sh(
                &room.rig.world.other,
                &["push", "-q", "origin", "main:task-t1"],
            );
            room.push("t1");
            assert_eq!(
                sh(&room.rig.world.remote, &["rev-parse", "task-t1"]),
                theirs
            );
        } else if case == "unreachable" {
            // The push fails: whether the repository has the work is not known.
            let away = room.rig.world.remote.with_extension("away");
            std::fs::rename(&room.rig.world.remote, &away).unwrap();
            room.push("t1");
            std::fs::rename(&away, &room.rig.world.remote).unwrap();
        } else {
            room.push("t1");
        }
        match case {
            "dirty" => write(&room.copy("t1").join("notes.txt"), "not handed in\n"),
            "ahead" => {
                room.hands_in("t1", "two.txt");
            }
            // A commit the copy alone holds.
            "unhanded" => {
                commit(&room.copy("t1"), "two.txt", "two\n", "Two");
            }
            _ => {}
        }
        let before = snapshot(&room.copy("t1"));
        room.make(u64::MAX).await;
        assert!(room.here("t1"), "{case}");
        assert_eq!(snapshot(&room.copy("t1")), before, "{case}");
    }
}

#[tokio::test]
async fn a_removed_copy_is_prepared_again_on_the_tasks_branch() {
    let room = Room::new("room-again", &[("t1", 100)]);
    room.make(u64::MAX).await;
    assert!(!room.here("t1"));
    assert!(
        room.rig
            .world
            .place
            .root()
            .join("mirrors/dept-1/shop.git/HEAD")
            .is_file()
    );
    let (status, body) = room
        .rig
        .call(Method::POST, "/t1/prepare", Some(access(true, false)))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["copy"]["branch"], "task-t1");
    assert!(body["copy"].get("removedWhy").is_none(), "{body}");
    assert!(body["copy"]["removedAt"].is_null(), "{body}");
    assert_eq!(
        sh(&room.copy("t1"), &["symbolic-ref", "HEAD"]),
        "refs/heads/task-t1"
    );
}

#[tokio::test]
async fn the_captain_removes_a_copy_with_build_output_as_before() {
    let room = Room::new("room-captain", &[("t1", 100)]);
    write(&room.copy("t1").join("dist/app.js"), "built\n");
    let (status, body) = room
        .rig
        .call(Method::DELETE, "/t1", Some(access(true, false)))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["skipped"][0]["dir"], "dist");
    assert!(body.get("bytes").is_none(), "{body}");
    assert!(body["copy"].get("removedWhy").is_none(), "{body}");
    assert!(!room.here("t1"));
}

// ── As the storage monitor asks ──────────────────────────────────────────────────────────────────────────────

const ALL: OverLimit = OverLimit {
    bytes: u64::MAX,
    complete: true,
};
const NOTHING: OverLimit = OverLimit {
    bytes: 0,
    complete: true,
};

#[tokio::test]
async fn the_value_the_monitor_holds_already_is_acted_on_and_its_end_ends_the_loop() {
    let room = Room::new("room-follow-first", &[("t1", 100)]);
    let (to, over) = watch::channel(ALL);
    drop(to);
    follow(room.deps.clone(), never(), over).await;
    assert!(!room.here("t1"));
}

#[tokio::test]
async fn nothing_over_the_threshold_removes_nothing() {
    let room = Room::new("room-follow-nothing", &[("t1", 100)]);
    let (to, over) = watch::channel(NOTHING);
    drop(to);
    follow(room.deps.clone(), never(), over).await;
    assert!(room.here("t1"));
}

#[tokio::test]
async fn each_value_sent_makes_a_pass_and_a_refused_copy_stays_put_off_over_them() {
    let room = Room::pair("room-follow-later");
    let extra = room.copy("t1").join("notes.txt");
    write(&extra, "not handed in\n");
    let (to, over) = watch::channel(NOTHING);
    let following = tokio::spawn(follow(room.deps.clone(), never(), over));
    to.send(ALL).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    while room.here("t2") {
        assert!(Instant::now() < until, "the value sent was not acted on");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // `t1`, the older, was refused before `t2` went. Nothing keeps it now, and the next pass leaves it.
    std::fs::remove_file(&extra).unwrap();
    to.send(ALL).unwrap();
    drop(to);
    following.await.unwrap();
    assert!(room.here("t1"));
}
