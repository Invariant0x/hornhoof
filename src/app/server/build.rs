use app_core::FeatureId;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

mod client_pins;
mod discovery;
#[path = "../../platform/server/src/open_rule.rs"]
mod open_rule;
use discovery::{Slice, canonical};

#[path = "../../platform/server/src/resources/build_rules.rs"]
mod build_rules;
/// The rules about grants are one file shared with the platform: what the build refuses here, the platform refuses too.
#[path = "../../platform/server/src/resources/rules.rs"]
mod rules;
use rules::Rule;

/// Explicit grants from the host. Binary metadata does not grant access to the file.
struct Grants {
    env: Vec<String>,
    dirs: Vec<Rule>,
    pins: Vec<String>,
    ports: Vec<String>,
}

fn storage_prefix(id: &str) -> String {
    FeatureId::parse(id)
        .expect("validated slice ID")
        .storage_prefix()
}

fn strings(value: &serde_json::Value, what: &str) -> Vec<String> {
    let text = |v: &serde_json::Value| {
        let text = v.as_str();
        text.unwrap_or_else(|| panic!("{what}: text expected"))
            .to_owned()
    };
    value
        .as_array()
        .map_or_else(Vec::new, |list| list.iter().map(text).collect())
}

/// `"ports"`: a list of names, or nothing. Anything else stops the build: a port is not lost by a slip of the pen.
fn ports_of(entry: &serde_json::Value, id: &str) -> Vec<String> {
    let Some(ports) = entry.get("ports") else {
        return Vec::new();
    };
    assert!(
        ports.is_array(),
        "resources.json: {id}: ports is a list of names"
    );
    strings(ports, id)
}

/// Reads `resources.json`; a bad grant (see `rules.rs`) or two slices reaching one place stops the build.
fn read_grants(path: &Path, ids: &[String]) -> std::collections::BTreeMap<String, Grants> {
    let all: serde_json::Value = serde_json::from_slice(&fs::read(path).expect("resources.json"))
        .unwrap_or_else(|e| panic!("resources.json: {e}"));
    let mut out = std::collections::BTreeMap::new();
    let mut every = Vec::new();
    let mut held = Vec::new();
    for (id, entry) in all.as_object().expect("resources.json: an object") {
        if id.starts_with('_') {
            continue;
        }
        // Keys, port names and their one holder are checked over the whole file, also when one slice is built.
        let object = entry
            .as_object()
            .unwrap_or_else(|| panic!("resources.json: {id}: an object"));
        let keys: Vec<&str> = object.keys().map(String::as_str).collect();
        build_rules::check_keys(id, &keys).unwrap_or_else(|e| panic!("resources.json: {e}"));
        let ports = ports_of(entry, id);
        held.push((id.clone(), ports.clone()));
        if !ids.contains(id) && env::var_os("APP_SLICE").is_some() {
            continue;
        }
        assert!(ids.contains(id), "resources.json: {id} is not a slice");
        let env = strings(&entry["env"], id);
        for name in &env {
            rules::check_env_rule(name).unwrap_or_else(|e| panic!("resources.json: {id}: {e}"));
        }
        let mut dirs = Vec::new();
        for (name, grant) in entry["dirs"].as_object().into_iter().flatten() {
            let root = grant["root"]
                .as_str()
                .and_then(rules::Root::parse)
                .unwrap_or_else(|| panic!("resources.json: {id}/{name}: unknown root"));
            let fallback = grant["fallback"].as_str().map(|f| {
                rules::Root::parse(f)
                    .unwrap_or_else(|| panic!("resources.json: {id}/{name}: unknown fallback"))
            });
            let rule = rules::Rule {
                slice: id.clone(),
                name: name.clone(),
                root,
                sub: grant["sub"].as_str().unwrap_or("").to_owned(),
                write: grant["write"].as_bool().unwrap_or(false),
                only: strings(&grant["only"], name),
                fallback,
            };
            rules::check_grant(&rule).unwrap_or_else(|e| panic!("resources.json: {e}"));
            every.push(rule.clone());
            dirs.push(rule);
        }
        let pins = strings(&entry["pins"], id);
        let grants = Grants {
            env,
            dirs,
            pins,
            ports,
        };
        out.insert(id.clone(), grants);
    }
    rules::check_ports(&held).unwrap_or_else(|e| panic!("resources.json: {e}"));
    rules::check_disjoint(ids, &every, &storage_prefix)
        .unwrap_or_else(|e| panic!("resources.json: {e}"));
    out
}

/// Names as Rust text: `"A","B",`.
fn quoted(names: &[String]) -> String {
    names.iter().map(|n| format!("{n:?},")).collect()
}

fn grants_code(grants: Option<&Grants>) -> (String, String) {
    let Some(Grants { env, dirs, .. }) = grants else {
        return ("&[]".into(), "&[]".into());
    };
    let dirs = dirs.iter().map(|rule| {
        let Rule { name, root, sub, write, only, fallback, .. } = rule;
        let only = quoted(only);
        let fallback = fallback.map_or("None".to_owned(), |f| format!("Some(app_platform::resources::Root::{f:?})"));
        format!(
            "app_platform::resources::Grant {{ name: {name:?}, root: app_platform::resources::Root::{root:?}, sub: {sub:?}, write: {write}, only: &[{only}], fallback: {fallback} }},"
        )
    });
    (
        format!("&[{}]", quoted(env)),
        format!("&[{}]", dirs.collect::<String>()),
    )
}

/// Every file under a folder.
fn files_of(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
    {
        if path.is_dir() {
            out.extend(files_of(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// A slice reaches `Resources` only through the `resources()` the host made for it: it may not build one for
/// another ID. The standard forbids the import by path; this refuses the same thing through `super::` and aliases.
fn refuse_own_resources(id: &str, dir: &Path) {
    for file in files_of(dir) {
        let found = build_rules::own_grant_in(&file)
            .unwrap_or_else(|e| panic!("{id}: {}: {e}", file.display()));
        if let Some(found) = found {
            panic!("{id}: {} builds its own grant ({found})", file.display());
        }
    }
}

/// The optional files of a slice's logic and what each adds to its module.
#[rustfmt::skip]
const PARTS: &[(&str, &str)] = &[
    ("document.rs", "mod document; pub(super) const RULE: app_platform::documents::Rule = document::save;"),
    ("boot.rs", "mod boot; pub(super) fn boot(worker: app_platform::work::Dispatch) { boot::start(worker); }"),
    ("instructions.rs", "mod instructions; #[allow(dead_code)] pub(super) const INSTRUCTIONS: app_platform::work::InstructionCompiler = instructions::compile;"),
    ("operations.rs", "mod operations; pub(super) const OPERATIONS: app_platform::operations::Handler = operations::handle;"),
    ("facts.rs", "mod facts; pub(super) const FACTS: app_platform::facts::Facts = facts::FACTS;"),
];

/// The real path of an optional file of a slice's logic, when it is there.
fn part_path(logic: &Path, file: &str) -> Option<PathBuf> {
    let path = logic.join(file);
    path.is_file().then(|| path.canonicalize().unwrap())
}

/// What a slice's module gets for resources: its own grants refused, the access code, and its line in the host test.
fn resource_scope(id: &str, dir: &Path, grants: Option<&Grants>, checks: &mut String) -> String {
    refuse_own_resources(id, dir);
    let module = id.replace('/', "_in_").replace('-', "_dash_");
    checks.push_str(&format!(
        "({id:?}, super::{module}::granted, {:?}),",
        storage_prefix(id)
    ));
    access_code(id, grants)
}

/// The grants of `resources.json` for the slices of this build. Read again when the file or the rules change.
fn grants_of(slices: &[Slice]) -> std::collections::BTreeMap<String, Grants> {
    println!("cargo:rerun-if-changed=resources.json");
    println!("cargo:rerun-if-changed=../../platform/server/src/resources/rules.rs");
    println!("cargo:rerun-if-changed=../../platform/server/src/resources/build_rules.rs");
    let manifest = env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory");
    let ids: Vec<String> = slices.iter().map(|s| s.id.clone()).collect();
    read_grants(&PathBuf::from(manifest).join("resources.json"), &ids)
}

/// The scope of one slice module: what it holds of the host's grant. `resources()` is what the slice's own code
/// calls; the host calls it once when it builds the routes, so a grant the platform refuses stops the start.
fn access_code(id: &str, grants: Option<&Grants>) -> String {
    let (env_rules, dir_grants) = grants_code(grants);
    let ports = grants.map_or_else(String::new, |g| quoted(&g.ports));
    let list = match grants.is_some_and(|g| !g.pins.is_empty()) {
        true => client_pins::list(),
        false => String::new(),
    };
    format!(
        "#[allow(unused_imports)] use app_platform::resources::{{Dir, Entry, FolderId, Kind, Lent, Lock, OpenFile, Stat, TempDir}};
         /// What this slice may be handed down to its own functions: a view, never a way to make another grant.
         type Access = &'static app_platform::resources::Resources;
         /// The one way this slice reaches the disk and the process environment: only what resources.json grants it.
         fn resources() -> Access {{
             static GRANTED: std::sync::OnceLock<app_platform::resources::Resources> = std::sync::OnceLock::new();
             GRANTED.get_or_init(|| app_platform::resources::Resources::new_ported({id:?}, {env_rules}, {dir_grants}, &[{ports}]))
         }}
         #[cfg(test)] pub(super) fn granted() -> &'static app_platform::resources::Resources {{ resources() }}\n{list}\n"
    )
}

/// The host's side of the rule: every slice holds its own ID, what was not granted is refused, the grants of
/// different slices never meet, and the platform's storage prefix is the one this script used for them.
fn resource_grants_test(checks: &str) -> String {
    // A build without that slice does not name it: then nobody holds the door.
    let door = match checks.contains("(\"shared/machines\",") {
        true => "shared/machines",
        false => "",
    };
    format!(
        "#[cfg(test)] mod resource_grants {{
            type Check = (&'static str, fn() -> &'static app_platform::resources::Resources, &'static str);
            fn all() -> Vec<Check> {{ vec![{checks}] }}
            pub(super) fn grant(id: &str) -> &'static app_platform::resources::Resources {{
                let (_, grant, _) = all().into_iter().find(|entry| entry.0 == id).expect(\"selected caller\");
                grant()
            }}
            #[test] fn every_slice_holds_only_its_own_grant() {{
                for (id, granted, _) in all() {{
                    let r = granted();
                    assert!(std::ptr::eq(grant(id), r));
                    assert_eq!(r.slice(), id);
                    assert!(r.env(\"HORNHOOF_NOT_GRANTED_TO_ANYONE\").is_err(), \"{{id}}\");
                    assert!(r.dir(\"not-granted\").is_err(), \"{{id}}\");
                    for key in [\"PATH\", \"HOME\", \"APP_DATA_DIR\", \"APP_SYSTEM_DIR\", \"HORNHOOF_PRIVATE_DIR\", \"HORNHOOF_HULLS_DIR\"] {{
                        assert!(r.env(key).is_err(), \"{{id}} {{key}}\");
                    }}
                    assert!(r.temp(\"probe\").is_ok(), \"{{id}}\");
                }}
            }}
            #[test] fn the_grants_of_different_slices_never_meet() {{
                let all = all();
                let granted: Vec<(&str, &[app_platform::resources::Grant])> = all.iter().map(|(id, g, _)| (*id, g().grants())).collect();
                app_platform::resources::check_disjoint(&granted).unwrap();
            }}
            #[test] fn only_machines_hold_the_door_of_the_machines() {{
                for (id, granted, _) in all() {{
                    assert_eq!(granted().door().is_ok(), id == {door:?}, \"{{id}}\");
                }}
            }}
            #[test] fn the_build_and_the_platform_name_every_slice_folder_alike() {{
                for (id, _, prefix) in all() {{
                    assert_eq!(app_platform::resources::prefix_of(id), prefix, \"{{id}}\");
                }}
            }}
        }}\n"
    )
}

/// JSON and typed handlers use the same policy, owner and catalog entry.
fn operation_entry(
    id: &str,
    module: &str,
    dir: &Path,
    has_handler: bool,
    extra: &mut String,
) -> String {
    let policy = dir.join("contract/operations.json");
    if !has_handler && !policy.exists() {
        return String::new();
    }
    assert!(
        !policy.is_symlink() && !dir.join("contract").is_symlink(),
        "{id}: linked policy"
    );
    let policy = policy.canonicalize().expect("operation contract");
    let contract = fs::read_to_string(&policy).expect("read operation contract");
    let lends = open_rule::returns_dir(id, Some(&contract), has_handler)
        .unwrap_or_else(|message| panic!("{message}"));
    if !has_handler {
        return String::new();
    }
    let open = if lends {
        extra.push_str(
            "pub(super) const OPEN: app_platform::operations::OpenHandler = operations::open;\n",
        );
        format!(".with_open({module}::OPEN)")
    } else {
        String::new()
    };
    format!(
        "({id:?}, app_platform::operations::Service::new({module}::OPERATIONS, include_str!({policy:?})){open}),"
    )
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"))
        .join("../../..");
    println!("cargo:rerun-if-env-changed=APP_SLICE");
    // The wrappers of the standard name the tree they build; a changed name makes cargo run this script again.
    println!("cargo:rerun-if-env-changed=HORNHOOF_TREE");
    println!("cargo:rerun-if-changed=../../../src/slices");
    println!("cargo:rerun-if-changed=discovery.rs");
    let slices = canonical(&root, env::var("APP_SLICE").ok());
    let grants = grants_of(&slices);

    let mut code = String::new();
    let mut entries = String::new();
    let mut rule_list = String::new();
    let mut boots = String::new();
    let mut compiler_list = String::new();
    let mut operations = String::new();
    let mut facts = String::new();
    let mut resource_checks = String::new();
    let mut binary_tests = String::new();
    for Slice {
        id,
        root: dir,
        logic,
        title,
    } in slices
    {
        assert!(FeatureId::parse(&id).is_some(), "Invalid feature id: {id}");
        println!("cargo:rerun-if-changed={}", dir.display());
        let api = logic.join("api.rs").canonicalize().unwrap();
        let module = id.replace('/', "_in_").replace('-', "_dash_");
        let test = dir.join("tests/binary.rs");
        if test.is_file() {
            let test = test.canonicalize().unwrap();
            binary_tests.push_str(&format!("#[path = {test:?}] mod {module};\n"));
        }
        let mut extra = String::new();
        let mut combine = String::new();
        let mut part = |file: &str| {
            let path = part_path(&logic, file);
            let declaration = PARTS.iter().find(|part| part.0 == file).map(|part| part.1);
            let found = path.inspect(|path| {
                extra.push_str(&format!(
                    "#[path = {path:?}] {}\n",
                    declaration.unwrap_or_default()
                ))
            });
            found.is_some()
        };
        if part("document.rs") {
            combine = format!(".merge(app_platform::documents::resource({id:?}, RULE))");
            rule_list.push_str(&format!("({id:?}, {module}::RULE),"));
        }
        if part("boot.rs") {
            boots.push_str(&format!("{module}::boot(worker.clone());\n"));
        }
        if part("instructions.rs") {
            compiler_list.push_str(&format!("({id:?}, {module}::INSTRUCTIONS),"));
        }
        let has_operations = part("operations.rs");
        if part("facts.rs") {
            facts.push_str(&format!("({id:?}, {module}::FACTS),"));
        }
        operations.push_str(&operation_entry(
            &id,
            &module,
            &dir,
            has_operations,
            &mut extra,
        ));
        let access = resource_scope(&id, &dir, grants.get(&id), &mut resource_checks);
        code.push_str(&format!(
            "mod {module} {{ {access} #[path = {api:?}] mod api; {extra}
                #[cfg(test)] #[allow(dead_code)] pub(super) fn ensure_catalog() {{ super::install_catalog(); }}
                pub(super) fn routes() -> axum::Router {{ resources(); api::router(){combine} }}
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
    code.push_str(&resource_grants_test(&resource_checks));
    // The tree this file was made for: `main.rs` refuses to compile it in another tree.
    code.push_str(&format!(
        "macro_rules! generated_for {{ () => {{ {:?} }}; }}\n",
        env::var("CARGO_MANIFEST_DIR").expect("Cargo manifest directory")
    ));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("routes.rs"), code).unwrap();
    // `tests/slices.rs` is made of this.
    fs::write(out.join("binary_tests.rs"), binary_tests).unwrap();
}
