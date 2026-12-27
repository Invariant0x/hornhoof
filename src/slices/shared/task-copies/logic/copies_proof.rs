//! Decision B: the agent's clone proven to hold nothing of the task that would be lost, by reading it as
//! data (F65's criteria in `F91-OWNER-REVIEW.md`; build output as Liza's R1–R4 allow). Git never runs in
//! the clone: Git on the mirror names what the commit taken last holds (`ls-tree`), whether the clone's
//! refs and logs name commits the mirror has (`cat-file --batch-check`; for a removal for room also that its
//! refs reach them, `rev-list`), and hands the commit's contents
//! (`cat-file --batch`); the server compares them with the clone's files, links, refs, logs and index,
//! each read without following a link. What is not proven is not clean: a difference keeps the clone as
//! `copy_has_work`, what cannot be read or understood as `copy_unverifiable`. Nothing is normalised: an
//! eol or filter rule of the tree makes a difference, the safe side.

use super::super::git::git_mirror_stream;
use super::*;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::BufRead;
use std::os::unix::ffi::OsStrExt;
use std::time::SystemTime;

/// Most names one pass looks at, and most bytes it compares; past them a clone cannot be proven clean.
const MAX_FILES: usize = 200_000;
const MAX_BYTES: u64 = 8 << 30;
/// Most bytes of the clone's refs, logs and index read by one pass.
const MAX_META: u64 = 64 << 20;
/// What in a clone's `.git` is an operation left half done, or a tree or objects of somewhere else.
const UNFINISHED: &[&str] = &[
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
    "BISECT_START",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
    "worktrees",
    "modules",
    "objects/info/alternates",
];
const PLAIN: u32 = 0o100_644;
const EXEC: u32 = 0o100_755;
const LINK: u32 = 0o120_000;
const GITLINK: u32 = 0o160_000;
/// A ref's or a log's commit that names nothing.
const NO_COMMIT: &str = "0000000000000000000000000000000000000000";

/// One path of the commit: its mode, object and size.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Want {
    mode: u32,
    oid: String,
    size: u64,
}

/// One file or link of the clone whose bytes are compared with the commit's.
struct Compare {
    path: Vec<u8>,
    oid: String,
    size: u64,
    link: bool,
}

/// What one pass found: what keeps the clone as work, what cannot be proven, the build output let go, and
/// the size, time and mode of every path of the commit (a second pass must find the same).
#[derive(Default)]
pub(super) struct Proof {
    work: Vec<String>,
    unproven: Vec<String>,
    pub(super) skipped: Vec<Skipped>,
    seen: Vec<(Vec<u8>, u64, Option<SystemTime>, u32)>,
}

impl Proof {
    /// The pass as a verdict: work found keeps the clone (`copy_has_work`, naming it), anything not proven
    /// too (`copy_unverifiable`).
    pub(super) fn clean(mut self) -> Result<Self, Refusal> {
        for list in [&mut self.work, &mut self.unproven] {
            list.sort();
            list.dedup();
        }
        if !self.work.is_empty() {
            return Err(Refusal {
                code: "copy_has_work",
                message: "the clone holds work that was not handed in, or that would be lost"
                    .into(),
                files: self.work.into_iter().take(MAX_LISTED).collect(),
                reason: None,
            });
        }
        if !self.unproven.is_empty() {
            return Err(Refusal {
                code: "copy_unverifiable",
                message: "the clone cannot be proven to hold nothing that would be lost".into(),
                files: self.unproven.into_iter().take(MAX_LISTED).collect(),
                reason: None,
            });
        }
        self.skipped.sort_by(|a, b| a.dir.cmp(&b.dir));
        self.seen.sort();
        Ok(self)
    }

    /// Whether a second pass found every path of the commit as the first one did.
    pub(super) fn same_as(&self, other: &Self) -> bool {
        self.seen == other.seen
    }
}

impl Place {
    /// One pass of the proof over the clone at `aside` (a name under the root) against `commit`, the head
    /// of the task's `branch` on the mirror at `mirror_rel`.
    pub(super) fn prove(
        &self,
        aside: &Path,
        mirror_rel: &Path,
        branch: &str,
        commit: &str,
    ) -> Result<Proof, Refusal> {
        let mut proof = Proof::default();
        let Ok(clone) = self.root.sub(aside) else {
            proof.unproven.push("(the clone cannot be opened)".into());
            return Ok(proof);
        };
        let mut want = self.tree_of(mirror_rel, commit)?;
        let named = self.prove_git(&clone, branch, commit, &want, &mut proof)?;
        self.known_to_mirror(mirror_rel, &named, &mut proof)?;
        // A submodule's work lives in a repository of its own, which is not looked into.
        want.retain(|path, w| {
            if w.mode == GITLINK {
                proof.unproven.push(lossy(path));
            }
            w.mode != GITLINK
        });
        let compare = walk(&clone, &mut want, &mut proof);
        // What the commit holds and the clone does not: deleted.
        proof.work.extend(want.keys().map(lossy));
        self.compare(&clone, mirror_rel, compare, &mut proof)?;
        Ok(proof)
    }

    /// Every path of `commit` with its mode, object and size, listed by Git on the mirror.
    fn tree_of(&self, mirror_rel: &Path, commit: &str) -> Result<BTreeMap<Vec<u8>, Want>, Refusal> {
        let args = ["ls-tree", "-r", "-l", "-z", "--full-tree", commit];
        let listed = self.on_mirror(mirror_rel, &args, Vec::new(), |out| {
            let mut tree = BTreeMap::new();
            let mut record = Vec::new();
            loop {
                record.clear();
                if out.read_until(0, &mut record).ok()? == 0 {
                    return Some(tree);
                }
                let record = record.strip_suffix(&[0]).unwrap_or(&record);
                let tab = record.iter().position(|&b| b == b'\t')?;
                let (head, path) = (
                    std::str::from_utf8(&record[..tab]).ok()?,
                    &record[tab + 1..],
                );
                let mut fields = head.split_ascii_whitespace();
                let mode = u32::from_str_radix(fields.next()?, 8).ok()?;
                let oid = fields.nth(1).filter(|oid| object_id(oid))?.to_owned();
                let size = fields.next()?.parse().unwrap_or(0);
                if tree.len() >= MAX_FILES {
                    return None;
                }
                tree.insert(path.to_vec(), Want { mode, oid, size });
            }
        })?;
        listed.ok_or_else(|| refuse("git", "the commit's files cannot be listed"))
    }

    /// The clone's `.git`, as data: a folder, no operation left half done, HEAD on the task's branch, that
    /// branch at `commit` and an index holding exactly the commit's files. Returns every commit its refs and
    /// logs name, with where it is named, for the mirror to be asked about (`known_to_mirror`).
    fn prove_git(
        &self,
        clone: &Dir,
        branch: &str,
        commit: &str,
        want: &BTreeMap<Vec<u8>, Want>,
        proof: &mut Proof,
    ) -> Result<BTreeMap<String, String>, Refusal> {
        let git = Path::new(".git");
        if !clone.stat(git).is_ok_and(|s| s.is_dir()) {
            proof.unproven.push(".git".into());
            return Ok(BTreeMap::new());
        }
        for name in UNFINISHED {
            if clone.stat(git.join(name)).is_ok() {
                proof.work.push(format!(".git/{name}"));
            }
        }
        let mut budget = MAX_META;
        let branch_ref = format!("refs/heads/{branch}");
        match read_meta(clone, &git.join("HEAD"), &mut budget) {
            Some(Some(head)) if head == format!("ref: {branch_ref}\n").as_bytes() => {}
            Some(Some(_)) => proof.work.push(".git/HEAD".into()),
            _ => proof.unproven.push(".git/HEAD".into()),
        }

        // Every commit a ref or a log names, with where it is named.
        let mut named: BTreeMap<String, String> = BTreeMap::new();
        let mut loose = None;
        for (rel, bytes) in files_under(clone, &git.join("refs"), &mut budget, proof) {
            let name = rel.strip_prefix(git).unwrap_or(&rel).to_string_lossy();
            match one_id(&bytes) {
                Some(oid) => {
                    if name == branch_ref {
                        loose = Some(oid.clone());
                    }
                    named.entry(oid).or_insert_with(|| lossy_path(&rel));
                }
                None if remote_head(&name, &bytes) => {}
                None => proof.unproven.push(lossy_path(&rel)),
            }
        }
        let mut packed = None;
        match read_meta(clone, &git.join("packed-refs"), &mut budget) {
            Some(Some(bytes)) => {
                for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                    let line = String::from_utf8_lossy(line);
                    if line.starts_with('#') {
                        continue;
                    }
                    let (oid, name) = match line.strip_prefix('^') {
                        Some(peeled) => (peeled, ""),
                        None => line.split_once(' ').unwrap_or(("", "")),
                    };
                    if !object_id(oid) || (!line.starts_with('^') && name.is_empty()) {
                        proof.unproven.push(".git/packed-refs".into());
                        break;
                    }
                    if name == branch_ref {
                        packed = Some(oid.to_owned());
                    }
                    named
                        .entry(oid.to_owned())
                        .or_insert_with(|| ".git/packed-refs".into());
                }
            }
            Some(None) => {}
            None => proof.unproven.push(".git/packed-refs".into()),
        }
        match loose.or(packed) {
            Some(at) if at == commit => {}
            Some(_) => proof.work.push(format!(".git/{branch_ref}")),
            None => proof.unproven.push(format!(".git/{branch_ref}")),
        }
        // The reflogs: a stash lives in `logs/refs/stash` as well, a commit reset away in `logs/HEAD`.
        for (rel, bytes) in files_under(clone, &git.join("logs"), &mut budget, proof) {
            for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                let mut ids = line.splitn(3, |&b| b == b' ');
                let pair = (ids.next(), ids.next());
                let (Some(old), Some(new)) = pair else {
                    proof.unproven.push(lossy_path(&rel));
                    break;
                };
                let (old, new) = (String::from_utf8_lossy(old), String::from_utf8_lossy(new));
                if !object_id(&old) || !object_id(&new) {
                    proof.unproven.push(lossy_path(&rel));
                    break;
                }
                for oid in [old, new] {
                    if oid != NO_COMMIT {
                        named
                            .entry(oid.into_owned())
                            .or_insert_with(|| lossy_path(&rel));
                    }
                }
            }
        }
        // N1 (F65): what a reset, merge or rebase left behind names a commit (a tree) as well.
        for name in ["ORIG_HEAD", "AUTO_MERGE"] {
            let rel = git.join(name);
            match read_meta(clone, &rel, &mut budget) {
                Some(None) => {}
                Some(Some(bytes)) => match one_id(&bytes) {
                    Some(oid) => {
                        named.entry(oid).or_insert_with(|| lossy_path(&rel));
                    }
                    None => proof.unproven.push(lossy_path(&rel)),
                },
                None => proof.unproven.push(lossy_path(&rel)),
            }
        }
        match read_meta(clone, &git.join("index"), &mut budget) {
            Some(Some(bytes)) => match index_entries(&bytes) {
                Some(entries) => compare_index(&entries, want, proof),
                None => proof.unproven.push(".git/index".into()),
            },
            _ => proof.unproven.push(".git/index".into()),
        }
        Ok(named)
    }

    /// Each commit named in the clone the mirror lacks is work never handed in: where it is named is kept.
    /// N2 (F65): known to the mirror is not reachable in it: an object the mirror holds only as garbage
    /// (a branch force-moved past it, not yet pruned) counts as known. So each named object must be reachable
    /// from the mirror's refs as well.
    fn known_to_mirror(
        &self,
        mirror_rel: &Path,
        named: &BTreeMap<String, String>,
        proof: &mut Proof,
    ) -> Result<(), Refusal> {
        if named.is_empty() {
            return Ok(());
        }
        let mut input = Vec::new();
        for oid in named.keys() {
            input.extend_from_slice(oid.as_bytes());
            input.push(b'\n');
        }
        let args = ["cat-file", "--batch-check"];
        let missing = self.on_mirror(mirror_rel, &args, input.clone(), |out| {
            let mut missing = Vec::new();
            for line in out.lines() {
                let line = line.ok()?;
                if let Some(oid) = line.strip_suffix(" missing") {
                    missing.push(oid.to_owned());
                }
            }
            Some(missing)
        })?;
        let missing =
            missing.ok_or_else(|| refuse("git", "the mirror's commits cannot be looked up"))?;
        // Git cannot walk from an object it lacks: what is missing is answer enough.
        if missing.is_empty() {
            return self.reached_by_refs(mirror_rel, named, input, proof);
        }
        for oid in missing {
            if let Some(place) = named.get(&oid) {
                proof.work.push(place.clone());
            }
        }
        Ok(())
    }

    /// Keeps the clone when an object it names (`input`, one id a line) is reached by no ref of the mirror,
    /// so that `gc` there may drop it: where it is named is work.
    fn reached_by_refs(
        &self,
        mirror_rel: &Path,
        named: &BTreeMap<String, String>,
        input: Vec<u8>,
        proof: &mut Proof,
    ) -> Result<(), Refusal> {
        // `--stdin` before `--not`: an older Git would otherwise deny what it reads there as well.
        let args = ["rev-list", "--objects", "--stdin", "--not", "--all"];
        let listed = self.on_mirror(mirror_rel, &args, input, |out| {
            let (mut any, mut places) = (false, Vec::new());
            // An object's id, and for a tree or a blob its path, which need not be text.
            for line in out.split(b'\n') {
                let line = line.ok()?;
                any = true;
                let id = line.split(|&b| b == b' ').next().unwrap_or_default();
                if let Some(place) = std::str::from_utf8(id).ok().and_then(|id| named.get(id)) {
                    places.push(place.clone());
                }
            }
            Some((any, places))
        })?;
        let (any, places) =
            listed.ok_or_else(|| refuse("git", "what the mirror's refs reach cannot be read"))?;
        if any && places.is_empty() {
            proof.work.push(".git".into());
        }
        proof.work.extend(places);
        Ok(())
    }

    /// The bytes of each file and link in `compare` against the commit's, handed by Git on the mirror; read
    /// in full from the clone's file, never through a link.
    fn compare(
        &self,
        clone: &Dir,
        mirror_rel: &Path,
        compare: Vec<Compare>,
        proof: &mut Proof,
    ) -> Result<(), Refusal> {
        if compare.is_empty() {
            return Ok(());
        }
        if compare.iter().map(|c| c.size).sum::<u64>() > MAX_BYTES {
            proof
                .unproven
                .push("(more bytes than a proof reads)".into());
            return Ok(());
        }
        let mut input = Vec::new();
        for item in &compare {
            input.extend_from_slice(item.oid.as_bytes());
            input.push(b'\n');
        }
        let args = ["cat-file", "--batch"];
        let found = self.on_mirror(mirror_rel, &args, input, |out| {
            let mut work = Vec::new();
            let mut unproven = Vec::new();
            let mut header = Vec::new();
            for item in &compare {
                header.clear();
                out.read_until(b'\n', &mut header).ok()?;
                if header != format!("{} blob {}\n", item.oid, item.size).as_bytes() {
                    return None;
                }
                let rel = Path::new(OsStr::from_bytes(&item.path));
                let same = if item.link {
                    let mut blob = vec![0; usize::try_from(item.size).ok()?];
                    out.read_exact(&mut blob).ok()?;
                    clone
                        .read_link(rel)
                        .ok()
                        .map(|to| to.as_os_str().as_bytes() == blob.as_slice())
                } else {
                    same_bytes(out, item.size, clone.open_read(rel).ok())?
                };
                match same {
                    Some(true) => {}
                    Some(false) => work.push(lossy(&item.path)),
                    None => unproven.push(lossy(&item.path)),
                }
                let mut end = [0u8; 1];
                out.read_exact(&mut end).ok()?;
                if end != *b"\n" {
                    return None;
                }
            }
            Some((work, unproven))
        })?;
        let (work, unproven) = found
            .ok_or_else(|| refuse("git", "the commit's files cannot be read from the mirror"))?;
        proof.work.extend(work);
        proof.unproven.extend(unproven);
        Ok(())
    }

    /// Git on the mirror, local, held to its config being the server's (G1b), its output read by `read`;
    /// `None` when Git did not end well or `read` could not make sense of it.
    fn on_mirror<T>(
        &self,
        mirror_rel: &Path,
        args: &[&str],
        input: Vec<u8>,
        read: impl FnOnce(&mut dyn BufRead) -> Option<T>,
    ) -> Result<Option<T>, Refusal> {
        let mirror = self.abs(mirror_rel)?;
        self.guarded(mirror_rel, || {
            let (got, ok) = git_mirror_stream(&mirror, self.transports, args, input, read)
                .map_err(|m| refuse("git", m))?;
            Ok(got.filter(|_| ok))
        })
    }
}

/// The clone's names, `.git` aside, sorted against the commit's: each path of the commit is taken out of
/// `want` and, a file or link of the same kind, mode and size, comes back to have its bytes compared;
/// anything else is work. Untracked names in a real folder of build output at the top are let go and
/// counted (R1–R4). Empty folders hold nothing.
fn walk(clone: &Dir, want: &mut BTreeMap<Vec<u8>, Want>, proof: &mut Proof) -> Vec<Compare> {
    let mut compare = Vec::new();
    let mut stack: Vec<(PathBuf, Option<usize>)> = vec![(PathBuf::new(), None)];
    let mut names = 0usize;
    while let Some((dir, build)) = stack.pop() {
        let top = dir.as_os_str().is_empty();
        let Ok(entries) = clone.list(&dir) else {
            proof.unproven.push(lossy_path(&dir));
            continue;
        };
        for entry in entries {
            if top && entry.name == ".git" {
                continue;
            }
            names += 1;
            if names > MAX_FILES {
                proof
                    .unproven
                    .push("(more files than a proof reads)".into());
                return compare;
            }
            let rel = dir.join(&entry.name);
            let key = rel.as_os_str().as_bytes().to_vec();
            if entry.kind == Kind::Dir {
                let rebuildable = top
                    && entry
                        .name
                        .to_str()
                        .is_some_and(|name| REBUILDABLE.contains(&name));
                let build = if rebuildable {
                    proof.skipped.push(Skipped {
                        dir: lossy(&key),
                        files: 0,
                        bytes: 0,
                    });
                    Some(proof.skipped.len() - 1)
                } else {
                    build
                };
                stack.push((rel, build));
                continue;
            }
            let Ok(stat) = clone.stat(&rel) else {
                proof.unproven.push(lossy(&key));
                continue;
            };
            let Some(w) = want.remove(&key) else {
                match build.and_then(|at| proof.skipped.get_mut(at)) {
                    Some(skipped) => {
                        skipped.files += 1;
                        skipped.bytes += stat.len;
                    }
                    None => proof.work.push(lossy(&key)),
                }
                continue;
            };
            proof
                .seen
                .push((key.clone(), stat.len, stat.modified, stat.mode));
            let fits = match (w.mode, stat.kind) {
                (PLAIN, Kind::File) => stat.mode & 0o100 == 0,
                (EXEC, Kind::File) => stat.mode & 0o100 != 0,
                (LINK, Kind::Symlink) => true,
                _ => false,
            };
            if !fits || stat.len != w.size {
                proof.work.push(lossy(&key));
                continue;
            }
            compare.push(Compare {
                path: key,
                oid: w.oid,
                size: w.size,
                link: w.mode == LINK,
            });
        }
    }
    compare
}

/// Reads `size` bytes of a blob from `out` (always all of them, so the next one follows) against the
/// clone's `file`: `Some(true)` the same to its end, `Some(false)` different, `None` unreadable. `None`
/// overall when Git's output broke off.
fn same_bytes(out: &mut dyn BufRead, size: u64, file: Option<impl Read>) -> Option<Option<bool>> {
    const CHUNK: u64 = 64 * 1024;
    let mut file = file;
    let mut same = file.is_some().then_some(true);
    let mut blob = vec![0u8; usize::try_from(CHUNK).ok()?];
    let mut mine = blob.clone();
    let mut left = size;
    while left > 0 {
        let step = left.min(CHUNK);
        let n = usize::try_from(step).ok()?;
        out.read_exact(&mut blob[..n]).ok()?;
        if same == Some(true)
            && let Some(f) = file.as_mut()
        {
            same = match f.read_exact(&mut mine[..n]) {
                Ok(()) => Some(blob[..n] == mine[..n]),
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Some(false),
                Err(_) => None,
            };
        }
        left -= step;
    }
    if same == Some(true)
        && let Some(f) = file.as_mut()
    {
        // Grown since it was looked at: not the commit's.
        same = match f.read(&mut mine[..1]) {
            Ok(0) => Some(true),
            Ok(_) => Some(false),
            Err(_) => None,
        };
    }
    Some(same)
}

/// A file of the clone's `.git`, read without following a link, within `budget`: `Some(None)` when it is
/// not there, `None` when it cannot be read (or is not a plain file).
fn read_meta(clone: &Dir, rel: &Path, budget: &mut u64) -> Option<Option<Vec<u8>>> {
    let len = match clone.stat(rel) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(None),
        Ok(stat) if stat.is_file() && stat.len <= *budget => stat.len,
        _ => return None,
    };
    *budget -= len;
    let mut bytes = Vec::new();
    let file = clone.open_read(rel).ok()?;
    file.take(len.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    // Grown since it was looked at: read again by the second pass, not taken as it is.
    (u64::try_from(bytes.len()).ok()? <= len).then_some(Some(bytes))
}

/// Every plain file under `rel` in the clone's `.git`, with its bytes; a link or anything else under it,
/// or a file that cannot be read, is not proven.
fn files_under(
    clone: &Dir,
    rel: &Path,
    budget: &mut u64,
    proof: &mut Proof,
) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    match clone.stat(rel) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return found,
        Ok(stat) if stat.is_dir() => {}
        _ => {
            proof.unproven.push(lossy_path(rel));
            return found;
        }
    }
    let mut stack = vec![rel.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = clone.list(&dir) else {
            proof.unproven.push(lossy_path(&dir));
            continue;
        };
        for entry in entries {
            let path = dir.join(&entry.name);
            match entry.kind {
                Kind::Dir => stack.push(path),
                Kind::File => match read_meta(clone, &path, budget) {
                    Some(Some(bytes)) => found.push((path, bytes)),
                    _ => proof.unproven.push(lossy_path(&path)),
                },
                _ => proof.unproven.push(lossy_path(&path)),
            }
        }
    }
    found
}

/// A loose ref's one line: an object id. A symbolic ref or anything else is not.
fn one_id(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    object_id(text).then(|| text.to_owned())
}

/// `refs/remotes/<remote>/HEAD` naming a branch of that remote, which Git 2.48 and newer write at a
/// fetch: it holds no work of its own.
fn remote_head(name: &str, bytes: &[u8]) -> bool {
    name.strip_prefix("refs/remotes/")
        .and_then(|rest| rest.strip_suffix("/HEAD"))
        .is_some_and(|remote| {
            bytes
                .strip_prefix(format!("ref: refs/remotes/{remote}/").as_bytes())
                .and_then(|rest| rest.strip_suffix(b"\n"))
                .is_some_and(|branch| !branch.is_empty() && !branch.contains(&b'\n'))
        })
}

fn object_id(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// One entry of the index: its mode, object and stage.
type Staged = (u32, String, u16);

/// The entries of an index Git wrote in version 2 or 3, by path. `None` for anything else: version 4, a
/// split (`link`) or sparse (`sdir`) index, or bytes that do not add up.
fn index_entries(bytes: &[u8]) -> Option<BTreeMap<Vec<u8>, Staged>> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let half = |at: usize| -> Option<u16> {
        Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    };
    if bytes.get(..4)? != b"DIRC" {
        return None;
    }
    let version = word(4)?;
    if version != 2 && version != 3 {
        return None;
    }
    let count = usize::try_from(word(8)?).ok()?;
    // The trailing checksum.
    let end = bytes.len().checked_sub(20)?;
    let mut entries = BTreeMap::new();
    let mut at = 12;
    for _ in 0..count {
        let mode = word(at + 24)?;
        let oid: String = bytes
            .get(at + 40..at + 60)?
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let flags = half(at + 60)?;
        let mut name_at = at + 62;
        if flags & 0x4000 != 0 {
            if version < 3 {
                return None;
            }
            name_at += 2;
        }
        let rest = bytes.get(name_at..end)?;
        let len = usize::from(flags & 0x0fff);
        let len = if len < 0x0fff {
            len
        } else {
            rest.iter().position(|&b| b == 0)?
        };
        let name = rest.get(..len)?.to_vec();
        // Padded with one to eight zero bytes to a multiple of eight from the entry's start.
        let size = (name_at - at + len + 8) & !7;
        at += size;
        if at > end {
            return None;
        }
        entries.insert(name, (mode, oid, (flags >> 12) & 3));
    }
    // Extensions up to the checksum; the ones that move entries elsewhere are not read.
    while at < end {
        let signature = bytes.get(at..at + 4)?;
        if signature == b"link" || signature == b"sdir" {
            return None;
        }
        at = at
            .checked_add(8)?
            .checked_add(usize::try_from(word(at + 4)?).ok()?)?;
    }
    (at == end).then_some(entries)
}

/// The index against the commit: a conflict, or a path, mode or object other than the commit's, is work
/// staged and not committed.
fn compare_index(
    entries: &BTreeMap<Vec<u8>, Staged>,
    want: &BTreeMap<Vec<u8>, Want>,
    proof: &mut Proof,
) {
    for (path, (mode, oid, stage)) in entries {
        let same = *stage == 0
            && want
                .get(path)
                .is_some_and(|w| w.mode == *mode && w.oid == *oid);
        if !same {
            proof.work.push(lossy(path));
        }
    }
    for path in want.keys().filter(|path| !entries.contains_key(*path)) {
        proof.work.push(lossy(path));
    }
}

fn lossy(path: impl AsRef<[u8]>) -> String {
    String::from_utf8_lossy(path.as_ref()).into_owned()
}

fn lossy_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
