//! F08, the room at the limit of space: `make_room` removes the copies of finished tasks, the oldest first, and only
//! where nothing is lost. Each prohibition is asked with a copy that only it keeps, beside a newer one that may go:
//! the first stays with every file, the second goes.
use super::super::room::{Paused, follow, make_room};
use super::*;
use app_platform::storage::OverLimit;
use std::path::PathBuf;
use tokio::sync::watch;

/// The clock of a room when it is made.
const NOW: u64 = 1_700_000_000_000;
/// The signature a `CACHEDIR.TAG` of build output begins with.
const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n";

struct Room {
    rig: Rig,
    deps: Deps,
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
        let done: Vec<(&str, &str)> = tasks.iter().map(|(id, _)| (*id, "done")).collect();
        let board = Arc::new(Mutex::new(Some(board_of(&done))));
        let mut deps = rig.deps.clone();
        deps.clock = Arc::new(|| NOW);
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
        assert!(save(&store, &data).is_ok());
        Self { rig, deps, board }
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
        assert!(save(&store, &data).is_ok());
    }

    async fn make(&self, need: u64) -> u64 {
        make_room(&self.deps, need, true, &never())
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

/// The server stopped in the middle of removals: the clone that was being looked at is back with its work, the
/// one let go is deleted and recorded, deleted before the stop or after it, so its task takes a copy again.
#[tokio::test]
async fn a_removal_cut_short_by_a_stop_is_put_right_at_the_start() {
    let room = Room::new("room-cut-short", &[("t1", 1), ("t2", 2), ("t3", 3)]);
    std::fs::remove_dir_all(room.copy("t3")).unwrap();
    let root = room.rig.world.place.root().to_path_buf();
    write(&room.copy("t1").join("draft.txt"), "half done\n");
    for (task, folder) in [("t1", "removing"), ("t2", "gone")] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::rename(room.copy(task), root.join(folder).join(task)).unwrap();
    }
    settle(&room.deps).unwrap();
    assert!(room.copy("t1").join("draft.txt").is_file());
    assert_eq!(room.record("t1").removed_at, None);
    assert!(!root.join("gone/t2").exists());
    for task in ["t2", "t3"] {
        assert_eq!(room.record(task).removed_at, Some(NOW));
        assert_eq!(room.record(task).removed_why, Some(Why::Space));
    }
}

// Copies are written by git and agents, past the quota: making room must not need room.
#[tokio::test]
async fn copies_go_and_are_recorded_when_the_quota_is_already_full() {
    let mut room = Room::new("room-over-quota", &[("t1", 100), ("t2", 200)]);
    let data = room.rig.world.dir.join("data");
    room.deps.store = Arc::new(move || Store::new(data.clone(), 16).for_slice(SLICE_ID));
    room.make(u64::MAX).await;
    assert!(!room.here("t1") && !room.here("t2"));
    assert_eq!(room.record("t1").removed_at, Some(NOW));
    assert_eq!(room.record("t2").removed_at, Some(NOW));
}

#[tokio::test]
async fn a_turn_in_a_standing_copy_starts_past_the_quota() {
    let room = Room::new("room-turn-over-quota", &[("t1", 100)]);
    let data = room.rig.world.dir.join("data");
    let store = Store::new(data, 16).for_slice(SLICE_ID).unwrap();
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let token = "a".repeat(32);
    let place = &room.rig.world.place;
    assert!(open_turn_in(&store, place, &ready_turn(), &mira, "t1", &token, NOW).is_ok());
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
async fn the_age_is_the_latest_of_preparing_merge_and_send() {
    for step in ["integrated", "sent"] {
        let room = Room::new(&format!("room-age-{step}"), &[("t1", 100), ("t2", 200)]);
        let head = room.rig.world.mirror_ref("refs/heads/task-t1");
        room.change("t1", |e| match step {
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
    make_room(&room.deps, u64::MAX, false, &never());
    assert!(!room.here("t1") && room.here("t2") && room.here("t3"));
}

#[tokio::test]
async fn a_refused_copy_is_not_the_one_of_an_incomplete_measure() {
    let room = Room::new(
        "room-incomplete-refused",
        &[("t1", 100), ("t2", 200), ("t3", 300)],
    );
    write(&room.copy("t1").join("notes.txt"), "not handed in\n");
    make_room(&room.deps, u64::MAX, false, &never());
    assert!(room.here("t1") && !room.here("t2") && room.here("t3"));
}

#[tokio::test]
async fn nothing_is_removed_when_nothing_is_asked_for() {
    let room = Room::pair("room-none");
    assert_eq!(room.make(0).await, 0);
    assert!(room.here("t1") && room.here("t2"));
}

#[tokio::test]
async fn a_copy_that_was_refused_is_tried_again_at_the_next_pass() {
    let room = Room::pair("room-again");
    let extra = room.copy("t1").join("notes.txt");
    write(&extra, "not handed in\n");
    make_room(&room.deps, u64::MAX, true, &never());
    assert!(room.here("t1") && !room.here("t2"));
    std::fs::remove_file(&extra).unwrap();
    make_room(&room.deps, u64::MAX, true, &never());
    assert!(!room.here("t1"));
}

#[tokio::test]
async fn a_new_copy_waits_over_the_limit_only_while_a_turn_runs_in_another() {
    let mut room = Room::new("room-new-copy", &[("t1", 100)]);
    let target = room.rig.world.target("t2");
    room.rig.others.lock().unwrap().push(target);
    let data = room.rig.world.dir.join("data");
    room.deps.store = Arc::new(move || Store::new(data.clone(), 16).for_slice(SLICE_ID));
    let store = (room.deps.store)().unwrap();
    // `t1` cannot go: its task is not finished.
    let turn = Turn {
        board: board_of(&[("t1", "blocked"), ("t2", "active")]),
    };
    let ask = || {
        prepare_for(
            &store,
            &room.rig.world.place,
            &*room.deps.resolve,
            &turn,
            &local_owner(),
            "t2",
            NOW,
        )
    };
    let mark = |running: bool| {
        let mut record = load(&store).ok().unwrap();
        let entry = record.copies.get_mut("t1").unwrap();
        entry.turns = Vec::new();
        if running {
            entry.turns.push(TurnMark {
                started_at: NOW,
                by: "mira".into(),
                boot: boot().to_owned(),
                token: "a".repeat(32),
            });
        }
        assert!(save(&store, &record).is_ok());
    };
    mark(true);
    assert_eq!(ask(), Err(OperationError::Invalid("busy")));
    assert!(room.here("t1") && !room.here("t2"));
    // One that waits for room does not ask the repository: with it gone, the answer is still `busy`.
    let away = room.rig.world.remote.with_extension("away");
    std::fs::rename(&room.rig.world.remote, &away).unwrap();
    assert_eq!(ask(), Err(OperationError::Invalid("busy")));
    std::fs::rename(&away, &room.rig.world.remote).unwrap();
    let told = Store::new(room.rig.world.dir.join("data"), 16).storage_shortfall();
    assert_eq!(
        told.and_then(|(_, _, waits)| waits).as_deref(),
        Some("Task t2 waits for disk space: the copies of the tasks in work (t1) hold it.")
    );
    // Nobody works in the stuck copy: the new one is made, over the limit or not.
    mark(false);
    assert_eq!(ask(), Ok(()));
    assert!(room.here("t1") && room.here("t2"));
}

#[tokio::test]
async fn a_copy_that_is_made_leaves_nothing_to_tell() {
    let mut room = Room::new("room-made-copy", &[("t1", 100)]);
    let target = room.rig.world.target("t2");
    room.rig.others.lock().unwrap().push(target);
    let data = room.rig.world.dir.join("data");
    // A file that stays: past the warning level of this quota and under the quota itself.
    std::fs::write(data.join("ballast.bin"), vec![0u8; 1_000_000]).unwrap();
    let kept = data.clone();
    room.deps.store = Arc::new(move || Store::new(kept.clone(), 1_100_000).for_slice(SLICE_ID));
    let store = (room.deps.store)().unwrap();
    let turn = Turn {
        board: board_of(&[("t1", "blocked"), ("t2", "active")]),
    };
    let ask = || {
        prepare_for(
            &store,
            &room.rig.world.place,
            &*room.deps.resolve,
            &turn,
            &local_owner(),
            "t2",
            NOW,
        )
    };
    let mark = |running: bool| {
        let mut record = load(&store).ok().unwrap();
        let entry = record.copies.get_mut("t1").unwrap();
        entry.turns = Vec::new();
        if running {
            entry.turns.push(TurnMark {
                started_at: NOW,
                by: "mira".into(),
                boot: boot().to_owned(),
                token: "a".repeat(32),
            });
        }
        assert!(save(&store, &record).is_ok());
    };
    let told = || Store::new(data.clone(), 1_100_000).storage_shortfall();
    mark(true);
    assert_eq!(ask(), Err(OperationError::Invalid("busy")));
    assert!(told().is_some());
    mark(false);
    assert_eq!(ask(), Ok(()));
    assert!(room.here("t2"));
    assert!(told().is_none());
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
async fn a_task_off_the_board_whose_work_is_all_in_the_base_gives_up_its_copy() {
    let room = Room::pair("room-unlisted");
    *room.board.lock().unwrap() = Some(board_of(&[("t2", "done")]));
    room.make(u64::MAX).await;
    assert!(!room.here("t1"));
    assert_eq!(room.record("t1").removed_at, Some(NOW));
}

#[tokio::test]
async fn a_task_off_the_board_keeps_a_copy_with_work_kept_nowhere_else() {
    for work in ["ahead", "uncommitted", "unsent"] {
        let room = Room::pair(&format!("room-unlisted-{work}"));
        match work {
            "ahead" => {
                room.hands_in("t1", "work.txt");
            }
            "uncommitted" => write(&room.copy("t1").join("notes.txt"), "not handed in\n"),
            _ => {
                let head = room.rig.world.mirror_ref("refs/heads/task-t1");
                room.change("t1", |e| e.integrated = Some(mark(&head, 100)));
            }
        }
        *room.board.lock().unwrap() = Some(board_of(&[("t2", "done")]));
        room.only_the_other_goes().await;
    }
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
    assert_eq!(make_room(&room.deps, u64::MAX, true, &paused), 0);
    assert!(room.here("t1") && room.here("t2"));
    // The pause comes after the first copy.
    let asked = Arc::new(AtomicUsize::new(0));
    let paused: Paused = Arc::new(move || asked.fetch_add(1, Ordering::SeqCst) > 0);
    make_room(&room.deps, u64::MAX, true, &paused);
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

// ── 6: the repository the task is given now ──────────────────────────────────────────────────────────────────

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

// ── 11: what the mirror holds, not what the clone names ──────────────────────────────────────────────────────

impl Room {
    /// A commit of `file` in the task's copy, taken by the server. Returns the new head.
    fn hands_in(&self, id: &str, file: &str) -> String {
        commit(&self.copy(id), file, "work\n", "Work");
        hand_in(&self.rig.world, &self.rig.world.target(id))
    }

    fn mirror(&self) -> PathBuf {
        self.rig.world.place.root().join("mirrors/dept-1/shop.git")
    }
}

/// `t1` hands in a commit and then the same work rewritten, `t2` the same story with nothing rewritten; both are
/// sent. Returns the commit the amend left behind and the branch it was put aside under.
fn rewritten(name: &str) -> (Room, String, String) {
    let room = Room::pair(name);
    let first = room.hands_in("t1", "one.txt");
    write(&room.copy("t1").join("one.txt"), "work, said better\n");
    sh(
        &room.copy("t1"),
        &["commit", "-q", "-a", "--amend", "--no-edit"],
    );
    hand_in(&room.rig.world, &room.rig.world.target("t1"));
    room.hands_in("t2", "two.txt");
    room.hands_in("t2", "three.txt");
    for id in ["t1", "t2"] {
        room.rig.world.place.push_task(&room.rig.world.target(id));
    }
    let left = format!("refs/heads/left-task-t1-{}", &first[..8]);
    assert_eq!(sh(&room.mirror(), &["rev-parse", &left]), first);
    (room, first, left)
}

#[tokio::test]
async fn a_rewritten_commit_that_was_put_aside_does_not_keep_the_copy() {
    let (room, first, left) = rewritten("room-put-aside");
    room.make(u64::MAX).await;
    assert!(!room.here("t1"), "the mirror holds all the clone names");
    assert_eq!(sh(&room.mirror(), &["rev-parse", &left]), first);
}

#[tokio::test]
async fn a_commit_the_clone_names_and_no_ref_of_the_mirror_reaches_keeps_the_copy() {
    let (room, first, left) = rewritten("room-rewritten");
    // The mirror still has the commit, and nothing there holds it any more.
    sh(&room.mirror(), &["update-ref", "-d", &left]);
    sh(&room.mirror(), &["cat-file", "-e", &first]);
    room.only_the_other_goes().await;
}

// ── What stays after ─────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_copy_removed_for_room_says_why() {
    let room = Room::new("room-why", &[("t1", 100)]);
    room.make(u64::MAX).await;
    assert_eq!(room.record("t1").removed_why, Some(Why::Space));
    assert_eq!(json!(room.record("t1"))["removedWhy"], "space");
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

/// A record of an earlier version with its check, merge and send: read, and what holds the copy is kept.
#[test]
fn a_record_with_the_steps_of_an_earlier_version_is_read_and_keeps_its_marks() {
    let old = json!({
        "taskId": "t1", "departmentId": "dept-1", "repositoryId": "repo-1", "url": "u",
        "base": "main", "folder": "shop", "branch": "task-t1", "preparedAt": 1,
        "check": { "head": "h", "passed": true, "items": [], "at": 2 },
        "integrated": { "commit": "c", "at": 3 }, "merged": { "baseHead": "b", "head": "h" },
        "rule": { "image": "i", "argv": ["test"], "timeout": 60 }, "round": 1,
        "checks": { "run": "r", "seq": 1, "commit": "c", "round": 1, "result": "passed", "at": 4 },
        "executors": ["mira"], "sent": { "commit": "c", "at": 5 },
    });
    let record: Entry = serde_json::from_value(old).unwrap();
    let written = json!(record);
    assert_eq!(written["integrated"], json!({ "commit": "c", "at": 3 }));
    assert_eq!(written["sent"], json!({ "commit": "c", "at": 5 }));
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
    let store = (room.deps.store)().unwrap();
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let again = prepare_for(
        &store,
        &room.rig.world.place,
        &*room.deps.resolve,
        &ready_turn(),
        &mira,
        "t1",
        NOW,
    );
    assert_eq!(again, Ok(()));
    assert_eq!(room.record("t1").removed_at, None);
    assert_eq!(room.record("t1").removed_why, None);
    assert_eq!(
        sh(&room.copy("t1"), &["symbolic-ref", "HEAD"]),
        "refs/heads/task-t1"
    );
}

// ── As the storage monitor asks ──────────────────────────────────────────────────────────────────────────────

const ALL: OverLimit = OverLimit {
    bytes: u64::MAX,
    complete: true,
    short: None,
};
const NOTHING: OverLimit = OverLimit {
    bytes: 0,
    complete: true,
    short: None,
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
async fn each_value_sent_makes_a_pass_of_its_own() {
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
    // `t1`, the older, was refused before `t2` went. Nothing keeps it now, and the next pass takes it.
    std::fs::remove_file(&extra).unwrap();
    to.send(ALL).unwrap();
    drop(to);
    following.await.unwrap();
    assert!(!room.here("t1"));
}
