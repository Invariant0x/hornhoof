//! The path owns the full ID. A selected build never opens a neighbour's passport.
use app_core::FeatureId;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Slice {
    pub id: String,
    pub root: PathBuf,
    pub logic: PathBuf,
    pub title: String,
}

fn folders(dir: &Path) -> Vec<String> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let entry = entry.expect("unreadable slice directory");
        assert!(
            entry.file_type().unwrap().is_dir(),
            "expected a directory: {}",
            entry.path().display()
        );
        entries.push(entry.file_name().into_string().expect("invalid name"));
    }
    entries
}

fn declared(base: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    if !base.exists() {
        return ids;
    }
    for scope in folders(base) {
        let names = folders(&base.join(&scope));
        assert!(!names.is_empty(), "empty scope: {scope}");
        for name in names {
            let path = format!("{scope}/{name}");
            match scope.as_str() {
                FeatureId::COMMON => ids.push(path),
                FeatureId::DIRECTIONS => {
                    let features = folders(&base.join(&path));
                    assert!(!features.is_empty(), "empty direction: {name}");
                    ids.extend(features.into_iter().map(|f| format!("{path}/{f}")));
                }
                _ => panic!("unknown slice scope: {scope}"),
            }
        }
    }
    ids
}

fn assemble(base: &Path, id: String) -> Slice {
    let mut dir = base.to_path_buf();
    for part in id.split('/') {
        dir.push(part);
        assert!(
            dir.is_dir() && !dir.is_symlink(),
            "Unknown feature id: {id}"
        );
    }
    let path = dir.join("feature.json");
    assert!(
        path.is_file() && !path.is_symlink(),
        "{id}: missing feature.json"
    );
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(
        meta["id"].as_str(),
        Some(id.as_str()),
        "{}: path and id disagree",
        path.display()
    );
    let title = meta["title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| panic!("{id}: missing title"))
        .to_owned();
    let view = dir.join("ui/web/view.tsx");
    if let Some(screen) = meta.get("screen") {
        assert_eq!(
            screen.as_bool(),
            Some(view.is_file() && !view.is_symlink()),
            "{id}: declared screen and ui/web/view.tsx disagree"
        );
    }
    let logic = dir.join("logic");
    let api = logic.join("api.rs");
    assert!(
        api.is_file() && !api.is_symlink() && !logic.is_symlink(),
        "{id}: missing logic/api.rs"
    );
    Slice {
        id,
        title,
        logic,
        root: dir,
    }
}

pub(super) fn canonical(root: &Path, selection: Option<String>) -> Vec<Slice> {
    let base = root.join("src/slices");
    let mut ids = match selection {
        Some(s) => s.split(',').map(str::to_owned).collect(),
        None => declared(&base),
    };
    // A common compiler must run before the active direction's additions.
    ids.sort_by_key(|id| (!id.starts_with(FeatureId::COMMON), id.clone()));
    ids.dedup();
    ids.into_iter()
        .map(|id| {
            assert!(FeatureId::parse(&id).is_some(), "Invalid feature id: {id}");
            assemble(&base, id)
        })
        .collect()
}
