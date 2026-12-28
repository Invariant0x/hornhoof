//! The rules about what a host may grant a slice: plain data in, a refusal out, nothing but `std`.
//!
//! One text, two users: the platform checks a grant when it makes `Resources`, and the host's `build.rs`
//! includes this very file (`#[path]`) to refuse a bad `resources.json` while the server is being built,
//! so the two cannot disagree.

use std::collections::{BTreeMap, BTreeSet};

/// A kind of root a slice may be given a folder from. Each names a purpose, never a slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    /// The slice's own folder in the project's data, `APP_DATA_DIR/<storage prefix of the ID>`: the place the
    /// slice's records live. Derived from the slice's ID by the platform; the slice cannot name another.
    Own,
    /// The slice's own private folder, `<HORNHOOF_PRIVATE_DIR>/<storage prefix of the ID>`. Without the private
    /// folder configured it is not found: a secret never lands in the project's data by itself.
    OwnPrivate,
    /// `APP_DATA_DIR` itself, for a folder that predates the per-slice prefix. The grant must name the sub-folder.
    Data,
    /// `HORNHOOF_PRIVATE_DIR`, for files that predate the per-slice prefix. Not found when it is not set,
    /// unless the grant names `fallback: Data` (the only slice that kept that habit is `providers`).
    Private,
    /// `HORNHOOF_HULLS_DIR`: the folder with hull modules an operator adds. Not created.
    Hulls,
    /// A folder a program of the same user keeps in the temporary directory: `<temp>/<sub>-<euid>`. Read only, never
    /// made, and opened only when it is a folder of ours closed to others.
    UserTemp,
    /// `APP_SYSTEM_DIR`: the system's own store, outside every project. Not created.
    System,
}

impl Root {
    /// The name used in `resources.json`.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "own" => Self::Own,
            "own-private" => Self::OwnPrivate,
            "data" => Self::Data,
            "private" => Self::Private,
            "hulls" => Self::Hulls,
            "system" => Self::System,
            "user-temp" => Self::UserTemp,
            _ => return None,
        })
    }

    fn shared(self) -> bool {
        matches!(self, Self::Data | Self::Private | Self::System)
    }
}

/// One grant, as plain text.
#[derive(Clone, Debug)]
pub struct Rule {
    pub slice: String,
    pub name: String,
    pub root: Root,
    pub sub: String,
    pub write: bool,
    pub only: Vec<String>,
    pub fallback: Option<Root>,
}

/// What a slice never gets by name: the bases the platform alone resolves, and the test switches.
const BASE_KEYS: &[&str] = &[
    "APP_DATA_DIR",
    "APP_SYSTEM_DIR",
    "HORNHOOF_PRIVATE_DIR",
    "HORNHOOF_HULLS_DIR",
    "PATH",
    "HOME",
];

/// A variable a slice may be granted: its exact name, letters, digits and `_`. No pattern, no base key
/// (the platform alone knows where the data lives), no switch made for tests (`*_TEST_*`, `*_MOCK*`).
pub fn check_env_rule(name: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    if !plain {
        return Err(format!("bad environment rule {name:?}"));
    }
    if BASE_KEYS.contains(&name) {
        return Err(format!("{name} is a base of the platform, never granted"));
    }
    if name.contains("_TEST_") || name.contains("_MOCK") || name.ends_with("_TEST") {
        return Err(format!("{name} is a test switch, never granted"));
    }
    Ok(())
}

/// A relative name made of plain steps only: empty, or `a/b`, with no `.`, `..`, empty step or absolute start.
pub fn plain_path(path: &str) -> bool {
    path.is_empty()
        || path
            .split('/')
            .all(|step| !step.is_empty() && step != "." && step != ".." && !step.contains('\0'))
}

/// One grant on its own: the sub-folder and name limits are plain, a shared root is cut down, and so on.
pub fn check_grant(rule: &Rule) -> Result<(), String> {
    let at = format!("{}/{}", rule.slice, rule.name);
    check_name(rule).map_err(|e| format!("{at}: {e}"))?;
    check_only(rule).map_err(|e| format!("{at}: {e}"))?;
    check_root(rule).map_err(|e| format!("{at}: {e}"))?;
    check_fallback(rule).map_err(|e| format!("{at}: {e}"))
}

fn check_name(rule: &Rule) -> Result<(), String> {
    if rule.name.is_empty() || !plain_path(&rule.name) || rule.name.contains('/') {
        return Err("bad folder name".into());
    }
    if !plain_path(&rule.sub) {
        return Err(format!("bad sub-folder {:?}", rule.sub));
    }
    Ok(())
}

fn check_only(rule: &Rule) -> Result<(), String> {
    if let Some(name) = rule
        .only
        .iter()
        .find(|n| n.is_empty() || n.contains('/') || !plain_path(n))
    {
        return Err(format!("bad name limit {name:?}"));
    }
    if rule.only.iter().collect::<BTreeSet<_>>().len() != rule.only.len() {
        return Err("a name is limited twice".into());
    }
    Ok(())
}

/// What the root itself allows: never the whole data folder, a whole shared root only cut down by names, and the
/// operator's hulls folder never written.
fn check_root(rule: &Rule) -> Result<(), String> {
    let whole = rule.sub.is_empty();
    match rule.root {
        Root::Data if whole => Err("the whole data folder is never granted".into()),
        Root::Hulls if rule.write => Err("the operator's hulls folder is read-only".into()),
        Root::UserTemp => check_user_temp(rule),
        root if root.shared() && whole && rule.only.is_empty() => {
            Err("a whole shared root needs a name limit (`only`)".into())
        }
        _ => Ok(()),
    }
}

/// A folder of the same user in the temporary directory: read only, named by a plain word.
fn check_user_temp(rule: &Rule) -> Result<(), String> {
    let word = !rule.sub.is_empty()
        && rule
            .sub
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    match (rule.write, word) {
        (true, _) => Err("a user's folder in the temporary directory is read-only".into()),
        (_, false) => {
            Err("a user's folder in the temporary directory is named by one plain word".into())
        }
        _ => Ok(()),
    }
}

fn check_fallback(rule: &Rule) -> Result<(), String> {
    match rule.fallback {
        None => Ok(()),
        Some(Root::Data) if rule.root == Root::Private && !rule.sub.is_empty() => Ok(()),
        Some(_) => Err(
            "only a sub-folder of the private root may fall back, and only to the data folder"
                .into(),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    UserTemp,
    Data,
    Private,
    Hulls,
    System,
}

/// A place on disk a grant reaches: the base, the steps below it, and the first-level names it is cut to.
#[derive(Clone, Debug)]
struct Place {
    owner: String,
    label: String,
    base: Base,
    path: Vec<String>,
    only: Vec<String>,
}

fn steps(sub: &str) -> impl Iterator<Item = String> + '_ {
    sub.split('/').filter(|s| !s.is_empty()).map(str::to_owned)
}

fn places(rule: &Rule, prefix: &dyn Fn(&str) -> String) -> Vec<Place> {
    let own = || vec![prefix(&rule.slice)];
    let (base, mut path) = match rule.root {
        Root::Own => (Base::Data, own()),
        Root::OwnPrivate => (Base::Private, own()),
        Root::Data => (Base::Data, Vec::new()),
        Root::Private => (Base::Private, Vec::new()),
        Root::Hulls => (Base::Hulls, Vec::new()),
        Root::System => (Base::System, Vec::new()),
        Root::UserTemp => (Base::UserTemp, Vec::new()),
    };
    path.extend(steps(&rule.sub));
    let label = format!("{}/{}", rule.slice, rule.name);
    let mut out = vec![Place {
        owner: rule.slice.clone(),
        label: label.clone(),
        base,
        path: path.clone(),
        only: rule.only.clone(),
    }];
    if rule.fallback == Some(Root::Data) {
        out.push(Place {
            owner: rule.slice.clone(),
            label: format!("{label} (fallback)"),
            base: Base::Data,
            path,
            only: rule.only.clone(),
        });
    }
    out
}

fn overlap(a: &Place, b: &Place) -> bool {
    if a.base != b.base {
        return false;
    }
    let (short, long) = if a.path.len() <= b.path.len() {
        (a, b)
    } else {
        (b, a)
    };
    if !long.path.starts_with(&short.path) {
        return false;
    }
    if long.path.len() > short.path.len() {
        // `long` lies below `short`: reached only if `short` lets that first name through.
        return short.only.is_empty() || short.only.contains(&long.path[short.path.len()]);
    }
    short.only.is_empty()
        || long.only.is_empty()
        || short.only.iter().any(|n| long.only.contains(n))
}

/// The ports a host may grant: each a service of the platform that a slice reaches through `Resources`.
pub const PORTS: &[&str] = &["machine-door"];

/// Every granted port is known, named once and held by one slice. `slices`: each slice with the ports listed for it.
pub fn check_ports(slices: &[(String, Vec<String>)]) -> Result<(), String> {
    let mut held = BTreeMap::new();
    for (slice, ports) in slices {
        for port in ports {
            if !PORTS.contains(&port.as_str()) {
                return Err(format!("{slice}: unknown port {port:?}"));
            }
            match held.insert(port, slice) {
                Some(other) if other == slice => {
                    return Err(format!("{slice}: port {port:?} is named twice"));
                }
                Some(other) => {
                    return Err(format!("{other} and {slice} hold the same port {port:?}"));
                }
                None => {}
            }
        }
    }
    Ok(())
}

/// Eight hex digits naming a slice in a short folder (`/tmp/hh<tag>-…`): FNV-1a, 32 bits, of the slice ID.
pub fn short_tag(id: &str) -> String {
    format!("{:08x}", short_hash(id))
}

/// The number behind [`short_tag`]: what the build compares, and what the user's tag is made from.
pub fn short_hash(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Two slices never share a short folder tag, as they never share a storage prefix.
fn check_tags(slices: &[String]) -> Result<(), String> {
    for (n, a) in slices.iter().enumerate() {
        if let Some(b) = slices[n + 1..]
            .iter()
            .find(|b| *b != a && short_tag(b) == short_tag(a))
        {
            return Err(format!("{a} and {b} have the same short folder tag"));
        }
    }
    Ok(())
}

/// The grants of different slices never reach the same place, whether they write or only read: not equal,
/// not one inside the other, counting every slice's own folders (`Own`, `OwnPrivate`) even when it holds no grant,
/// and the fallback of a grant as a place of its own. A name limit narrows a grant to the names it lists.
/// `slices` is every slice of the build; `prefix` is the storage's folder name for a slice ID.
pub fn check_disjoint(
    slices: &[String],
    rules: &[Rule],
    prefix: &dyn Fn(&str) -> String,
) -> Result<(), String> {
    check_tags(slices)?;
    let mut all: Vec<Place> = Vec::new();
    for id in slices {
        for base in [Base::Data, Base::Private] {
            all.push(Place {
                owner: id.clone(),
                label: format!("{id} (its own folders)"),
                base,
                path: vec![prefix(id)],
                only: Vec::new(),
            });
        }
    }
    for rule in rules {
        all.extend(places(rule, prefix));
    }
    for (n, a) in all.iter().enumerate() {
        for b in &all[n + 1..] {
            if a.owner != b.owner && overlap(a, b) {
                return Err(format!("{} and {} reach the same place", a.label, b.label));
            }
        }
    }
    Ok(())
}
