use app_core::FeatureId;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn directories(base: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if !base.exists() {
        return names;
    }
    for entry in fs::read_dir(base).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            let name = entry.file_name().into_string().unwrap();
            if !name.starts_with('.') {
                names.push(name);
            }
        }
    }
    names.sort();
    names
}

/// One feature slice: its public ID, the folder with `feature.json`, the folder with its Rust code
/// (`api.rs`, `document.rs`, `boot.rs`, `instructions.rs`) and the web view the build expects.
struct Slice {
    id: String,
    root: PathBuf,
    logic: PathBuf,
    view: PathBuf,
}

fn passport_id(dir: &Path) -> Result<String, String> {
    let path = dir.join("feature.json");
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    meta["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: missing id", path.display()))
}

/// Canonical slices: `src/slices/<name>/` with `feature.json`, `logic/` and `ui/web/`.
/// With `selection` (APP_SLICE) set, a slice whose passport cannot be read is not part of the
/// build and does not stop it; without a selection it is an error.
fn canonical(root: &Path, selection: bool) -> Vec<Slice> {
    let base = root.join("src/slices");
    directories(&base)
        .into_iter()
        .filter_map(|name| {
            let dir = base.join(name);
            let id = match passport_id(&dir) {
                Ok(id) => id,
                Err(_) if selection => return None,
                Err(message) => panic!("{message}"),
            };
            Some(Slice {
                id,
                logic: dir.join("logic"),
                view: dir.join("ui/web/view.tsx"),
                root: dir,
            })
        })
        .collect()
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"))
        .join("../../..");
    println!("cargo:rerun-if-env-changed=APP_SLICE");
    // The wrappers of the standard name the tree they build; a changed name makes cargo run this script again.
    println!("cargo:rerun-if-env-changed=HORNHOOF_TREE");
    println!("cargo:rerun-if-changed=../../../src/slices");
    let mut slices = canonical(&root, env::var_os("APP_SLICE").is_some());
    slices.sort_by(|a, b| a.id.cmp(&b.id));
    for pair in slices.windows(2) {
        assert!(
            pair[0].id != pair[1].id,
            "Duplicate feature id: {}",
            pair[0].id
        );
    }
    if let Ok(selection) = env::var("APP_SLICE") {
        let wanted: Vec<&str> = selection.split(',').collect();
        for id in &wanted {
            assert!(
                slices.iter().any(|s| s.id == *id),
                "Unknown feature id: {id}"
            );
        }
        slices.retain(|s| wanted.contains(&s.id.as_str()));
    }

    let mut code = String::new();
    let mut entries = String::new();
    let mut rule_list = String::new();
    let mut boots = String::new();
    let mut compiler_list = String::new();
    let mut operations = String::new();
    let mut facts = String::new();
    for Slice {
        id,
        root: dir,
        logic,
        view,
    } in slices
    {
        assert!(FeatureId::parse(&id).is_some(), "Invalid feature id: {id}");
        println!("cargo:rerun-if-changed={}", dir.display());
        for file in [logic.join("api.rs"), view, dir.join("feature.json")] {
            assert!(file.is_file(), "{id}: missing {}", file.display());
        }
        let meta: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("feature.json")).unwrap())
                .unwrap_or_else(|e| panic!("{id}/feature.json: {e}"));
        let title = meta["title"]
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| panic!("{id}: missing title"));
        let api = logic.join("api.rs").canonicalize().unwrap();
        let module = id.replace('/', "_in_").replace('-', "_dash_");
        let mut extra = String::new();
        let mut combine = String::new();
        if logic.join("document.rs").is_file() {
            let path = logic.join("document.rs").canonicalize().unwrap();
            extra.push_str(&format!(
                "#[path = {path:?}] mod document; pub(super) const RULE: app_platform::documents::Rule = document::save;\n"
            ));
            combine = format!(".merge(app_platform::documents::resource({id:?}, RULE))");
            rule_list.push_str(&format!("({id:?}, {module}::RULE),"));
        }
        if logic.join("boot.rs").is_file() {
            let path = logic.join("boot.rs").canonicalize().unwrap();
            extra.push_str(&format!(
                "#[path = {path:?}] mod boot; pub(super) fn boot(worker: app_platform::work::Dispatch) {{ boot::start(worker); }}\n"
            ));
            boots.push_str(&format!("{module}::boot(worker.clone());\n"));
        }
        if logic.join("instructions.rs").is_file() {
            let path = logic.join("instructions.rs").canonicalize().unwrap();
            extra.push_str(&format!(
                "#[path = {path:?}] mod instructions; #[allow(dead_code)] pub(super) const INSTRUCTIONS: app_platform::work::InstructionCompiler = instructions::compile;\n"
            ));
            compiler_list.push_str(&format!("({id:?}, {module}::INSTRUCTIONS),"));
        }
        if logic.join("operations.rs").is_file() {
            let path = logic.join("operations.rs").canonicalize().unwrap();
            extra.push_str(&format!(
                "#[path = {path:?}] mod operations; pub(super) const OPERATIONS: app_platform::operations::Handler = operations::handle;\n"
            ));
            operations.push_str(&format!("({id:?}, {module}::OPERATIONS),"));
        }
        if logic.join("facts.rs").is_file() {
            let path = logic.join("facts.rs").canonicalize().unwrap();
            extra.push_str(&format!(
                "#[path = {path:?}] mod facts; pub(super) const FACTS: app_platform::facts::Facts = facts::FACTS;\n"
            ));
            facts.push_str(&format!("({id:?}, {module}::FACTS),"));
        }
        code.push_str(&format!(
            "mod {module} {{ #[path = {api:?}] mod api; {extra}
                #[cfg(test)] #[allow(dead_code)] pub(super) fn ensure_catalog() {{ super::install_catalog(); }}
                pub(super) fn routes() -> axum::Router {{ api::router(){combine} }}
            }}\n"
        ));
        entries.push_str(&format!("({id:?}, {title:?}, {module}::routes()),\n"));
    }
    code.push_str(&format!(
        "fn registry() -> Vec<(&'static str, &'static str, axum::Router)> {{ vec![{entries}] }}"
    ));
    // The platform asks this catalog by public ID; the generated code names no platform detail beyond the types.
    code.push_str(&format!(
        "fn catalog() -> app_platform::catalog::Catalog {{ app_platform::catalog::Catalog::new(vec![{rule_list}], vec![{compiler_list}], vec![{operations}]).with_facts({{ let mut all = vec![{facts}]; all.extend(legacy_facts()); all }}).with_legacy_storage(legacy_storage()) }} #[allow(dead_code)] pub(crate) fn install_catalog() {{ #[cfg(test)] {{ static ONCE: std::sync::Once = std::sync::Once::new(); ONCE.call_once(|| app_platform::catalog::install(catalog())); }} #[cfg(not(test))] app_platform::catalog::install(catalog()); }}"
    ));
    if boots.is_empty() {
        code.push_str("fn boot_features(_worker: app_platform::work::Dispatch) {}");
    } else {
        code.push_str(&format!(
            "fn boot_features(worker: app_platform::work::Dispatch) {{ {boots} }}"
        ));
    }
    // The tree this file was made for: `main.rs` refuses to compile it in another tree.
    code.push_str(&format!(
        "macro_rules! generated_for {{ () => {{ {:?} }}; }}\n",
        env::var("CARGO_MANIFEST_DIR").expect("Cargo manifest directory")
    ));
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("routes.rs");
    fs::write(output, code).unwrap();
}
