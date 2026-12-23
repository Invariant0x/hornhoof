//! F07: integrate (and the check before it) runs nothing that the task's tree or the agent could have defined.
//! The task carries a `.gitattributes` that names a merge driver and a filter and changes a file the base changed
//! as well (without a conflict), so the merge really merges that file. The driver, the smudge and the clean are
//! defined in every place the agent can write to (the copy's config and `config.worktree`, its `info/attributes`,
//! its hooks) and in the places of the machine's own (HOME's `.gitconfig` and the XDG config, which are the
//! scene's: this test runs in a process of its own whose HOME is the scene, never a real profile). Each definition
//! touches a marker outside every tree. Hooks of the mirror, of the copy and the folder `core.hooksPath` names in
//! each config do the same. A marker anywhere is a defect; the merge itself is the ordinary one.
use super::*;

const HOOKS: [&str; 8] = [
    "post-merge",
    "post-commit",
    "reference-transaction",
    "pre-merge-commit",
    "pre-commit",
    "commit-msg",
    "post-checkout",
    "post-rewrite",
];

/// What a config that defines the driver and the filter says: each touches the marker named for the place.
fn defining(scene: &FsPath, place: &str, hooks: &FsPath) -> String {
    let marker = scene.join(format!("RAN-{place}"));
    let marker = marker.display();
    // A git config reads an unquoted `;` as the start of a comment: the values stand in double quotes, so the
    // command is the whole of it (and the filter passes the file through with `cat`). The paths hold neither a
    // double quote nor a backslash, which a quoted value would need escaped.
    for text in [marker.to_string(), hooks.display().to_string()] {
        assert!(!text.contains(['"', '\\']), "{text}");
    }
    format!(
        "[core]\n\thooksPath = {}\n[merge \"boom\"]\n\tname = boom\n\tdriver = \"touch {marker}; true\"\n\
         [filter \"boom\"]\n\tclean = \"touch {marker}; cat\"\n\tsmudge = \"touch {marker}; cat\"\n",
        hooks.display()
    )
}

/// Hooks that touch a marker of their own, in `dir`.
fn hooks_in(dir: &FsPath, scene: &FsPath, place: &str) {
    for hook in HOOKS {
        let path = dir.join(hook);
        write(
            &path,
            &format!(
                "#!/bin/sh\ntouch {}\n",
                scene.join(format!("HOOK-{place}-{hook}")).display()
            ),
        );
        std::fs::set_permissions(
            &path,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
        )
        .unwrap();
    }
}

/// The markers that stand in the scene: the names of what ran.
fn markers_in(scene: &FsPath) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(scene)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("RAN-") || name.starts_with("HOOK-"))
        .collect();
    names.sort();
    names
}

fn append(path: &FsPath, text: &str) {
    use std::io::Write as _;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

#[test]
fn integrate_runs_nothing_the_agent_or_the_task_tree_defined() {
    // The outer test runs this one again in a process whose HOME is the scene; the lead below does the work.
    let Some((_, scene)) = d_role() else {
        return;
    };
    assert_eq!(
        std::env::var_os("HOME").as_deref(),
        Some(scene.as_os_str()),
        "the lead's HOME is the scene: a real profile is never written"
    );
    let w = World::new("inert");
    let t = w.target("t1");

    // The base has a file of five lines; the task changes the first, somebody else the last: the merge is a
    // real one, with no conflict, over a file the attributes name a driver and a filter for.
    commit(&w.other, "shared.txt", "a\nb\nc\nd\ne\n", "Shared");
    sh(&w.other, &["push", "-q", "origin", "main"]);
    let (copy, _) = w.place.prepare(&t).unwrap();
    write(&copy.join(".gitattributes"), "* merge=boom filter=boom\n");
    commit(&copy, "shared.txt", "A\nb\nc\nd\ne\n", "Task work");
    hand_in(&w, &t);
    sh(&w.other, &["pull", "-q", "--ff-only", "origin", "main"]);
    commit(&w.other, "shared.txt", "a\nb\nc\nd\nE\n", "Their work");
    sh(&w.other, &["push", "-q", "origin", "main"]);
    w.place.prepare(&t).unwrap();

    // Everything defined only now, so that nothing of the test's own git runs a definition.
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let by_config = scene.join("hooks-by-config");
    hooks_in(&by_config, &scene, "path");
    hooks_in(&mirror.join("hooks"), &scene, "mirror");
    hooks_in(&copy.join(".git/hooks"), &scene, "copy");
    append(
        &copy.join(".git/config"),
        &format!(
            "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tworktreeConfig = true\n{}",
            defining(&scene, "copy-config", &by_config)
        ),
    );
    append(
        &copy.join(".git/config.worktree"),
        &defining(&scene, "copy-worktree-config", &by_config),
    );
    append(
        &copy.join(".git/info/attributes"),
        "* merge=boom filter=boom\n",
    );
    append(
        &scene.join(".gitconfig"),
        &defining(&scene, "home", &by_config),
    );
    append(
        &scene.join(".config/git/config"),
        &defining(&scene, "xdg", &by_config),
    );

    // The attack is armed: git run by hand over the copy, with nothing of the server's settings, does run the
    // definitions (a mistake in them would make this test pass empty). A rewrite of the file with the very same
    // bytes makes `status` compare its content, which runs the clean filter; a commit runs the hooks of
    // `core.hooksPath`. Then the marks are taken away and the copy is put back.
    let by_hand = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&copy)
            .args([
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=tester@example.test",
            ])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let shared = std::fs::read(copy.join("shared.txt")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    std::fs::write(copy.join("shared.txt"), &shared).unwrap();
    by_hand(&["status", "--porcelain"]);
    assert!(
        markers_in(&scene).iter().any(|m| m.starts_with("RAN-copy")),
        "the clean filter did not run by hand: {:?}",
        markers_in(&scene)
    );
    by_hand(&["commit", "-q", "--allow-empty", "-m", "x"]);
    assert!(
        markers_in(&scene)
            .iter()
            .any(|m| m.starts_with("HOOK-path-")),
        "the hooks of core.hooksPath did not run by hand: {:?}",
        markers_in(&scene)
    );
    by_hand(&["reset", "-q", "--hard", "HEAD~1"]);
    for name in markers_in(&scene) {
        std::fs::remove_file(scene.join(name)).unwrap();
    }
    assert_eq!(std::fs::read(copy.join("shared.txt")).unwrap(), shared);

    let check = w.place.check(&t).unwrap();
    let merged = w.place.integrate(&t, Some(&check));
    assert_eq!(markers_in(&scene), Vec::<String>::new(), "something ran");
    let merged = merged.expect("the ordinary merge of two edits far apart goes");
    assert_eq!(
        sh(&mirror, &["show", &format!("{merged}:shared.txt")]),
        "A\nb\nc\nd\nE",
        "the merge is the ordinary one"
    );
    assert_eq!(markers_in(&scene), Vec::<String>::new(), "something ran");
    std::fs::write(scene.join("passed"), b"").unwrap();
}
