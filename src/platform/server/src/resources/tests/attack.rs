use super::*;

// ---- attacks of the lead (Liza Opus), kept as they were handed over ----------------------------------------
// Независимые атакующие тесты ведущей (Лиза Opus) для app_platform::resources.
// В ветку НЕ коммитятся: подкладываются в изолированный снимок коммита (git archive) в конец
// src/platform/server/src/resources/tests.rs и запускаются `cargo test -p app-platform resources::`.
// Используют только публичный API модуля и вспомогательные функции тестового модуля Sonnet
// (`new`, `slice`, `lookup`/`set` — если их имена изменятся, поправить здесь).

mod opus_attack {
    use super::super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("opus-port-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn denied(r: io::Result<impl std::fmt::Debug>) {
        let e = r.expect_err("must be refused");
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
    }

    // P1: an empty or "." name must not lift the `only` limit of a shared root.
    #[test]
    fn opus_empty_name_never_lifts_the_name_limit() {
        let base = tmp("only");
        std::fs::create_dir_all(base.join("other-slice")).unwrap();
        std::fs::write(base.join("other-slice/secret"), b"x").unwrap();
        let dir = Dir::open_root(&base, true, &["mine.key"]).unwrap();
        denied(dir.sub(""));
        denied(dir.sub("."));
        denied(dir.join(""));
        denied(dir.set_mode("", 0o777));
        denied(dir.remove_dir_all("."));
        denied(dir.read("other-slice/secret"));
        denied(dir.write("other-slice/x", b"y", 0o600));
        // listing the root shows only granted names
        let names: Vec<_> = dir.list("").unwrap().into_iter().map(|e| e.name).collect();
        assert!(names.iter().all(|n| n == "mine.key"), "{names:?}");
        assert!(base.join("other-slice/secret").exists());
        assert_ne!(
            std::fs::metadata(&base).unwrap().permissions().mode() & 0o777,
            0o777
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    // Traversal and absolute names in every write-like operation, including the second name of rename.
    #[test]
    fn opus_every_operation_refuses_names_that_leave_the_root() {
        let base = tmp("trav");
        let outside = base.join("../opus-outside-target");
        let _ = std::fs::remove_file(&outside);
        let dir = Dir::open_root(&base.join("."), true, &[]).unwrap();
        std::fs::write(base.join("a"), b"a").unwrap();
        for bad in [
            "../opus-outside-target",
            "/etc/passwd",
            "x/../../opus-outside-target",
            "a\0b",
        ] {
            denied(dir.write(bad, b"z", 0o600));
            denied(dir.write_new(bad, b"z", 0o600));
            denied(dir.create_dir_all(bad, 0o700));
            denied(dir.rename("a", bad));
            denied(dir.join(bad));
            denied(dir.sub(bad));
        }
        assert!(!outside.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    // A link to outside, at the end or in the middle, is never followed for read, write, list, rename or chmod.
    #[test]
    fn opus_links_out_of_the_root_are_never_followed() {
        let base = tmp("link");
        let out = tmp("link-out");
        std::fs::write(out.join("f"), b"secret").unwrap();
        symlink(&out, base.join("d")).unwrap();
        symlink(out.join("f"), base.join("f")).unwrap();
        let dir = Dir::open_root(&base, true, &[]).unwrap();
        assert!(dir.read("f").is_err());
        assert!(dir.read("d/f").is_err());
        assert!(dir.list("d").is_err());
        assert!(dir.write("d/new", b"x", 0o600).is_err());
        assert!(
            dir.set_mode("f", 0o777).is_err()
                || std::fs::metadata(out.join("f"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
                    != 0o777
        );
        assert!(dir.sub("d").is_err());
        assert!(dir.create_dir_all("d/x", 0o700).is_err());
        assert!(!out.join("new").exists() && !out.join("x").exists());
        assert_eq!(std::fs::read(out.join("f")).unwrap(), b"secret");
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&out);
    }

    // A read-only grant changes nothing, also through sub() and rename.
    #[test]
    fn opus_read_only_stays_read_only_through_sub() {
        let base = tmp("ro");
        std::fs::create_dir_all(base.join("s")).unwrap();
        std::fs::write(base.join("s/f"), b"1").unwrap();
        let dir = Dir::open_root(&base, false, &[]).unwrap();
        let sub = dir.sub("s").unwrap();
        denied(sub.write("f", b"2", 0o600));
        denied(sub.remove_file("f"));
        denied(sub.rename("f", "g"));
        denied(sub.set_mode("f", 0o777));
        denied(dir.remove_dir_all("s"));
        assert_eq!(std::fs::read(base.join("s/f")).unwrap(), b"1");
        let _ = std::fs::remove_dir_all(&base);
    }
}

// P2: without HORNHOOF_PRIVATE_DIR a private grant must not land in the project's data folder.
mod opus_attack_private {
    use super::*;
    #[test]
    fn opus_private_grant_is_not_configured_without_the_private_dir() {
        let world = World::new(); // sets only APP_DATA_DIR
        let r = slice(&[]);
        let result = r.dir("private");
        assert!(
            result
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
            "a secret root must be unconfigured, got {:?}",
            result.as_ref().map(|d| d.path().to_path_buf())
        );
        assert!(!world.root.join("data/identity.pk8").exists());
    }
}

// ---- P1: a name that means the folder itself ---------------------------------------------------------------------

#[test]
fn a_limited_folder_never_hands_out_the_whole_root_by_an_empty_name() {
    let world = World::new();
    let shared = world.root.join("data");
    std::fs::write(shared.join("other-slice.key"), b"not yours").unwrap();
    set("HORNHOOF_PRIVATE_DIR", &shared);
    let dir = slice(&[]).dir("private").unwrap();
    for rel in ["", ".", "./", "./."] {
        refused(dir.sub(rel));
        refused(dir.sub_create(rel, 0o700));
        refused(dir.join(rel));
        refused(dir.set_mode(rel, 0o777));
        refused(dir.remove_dir_all(rel));
        refused(dir.remove_dir(rel));
        refused(dir.create_dir_all(rel, 0o700));
        refused(dir.write(rel, b"x", 0o600));
        refused(dir.read(rel));
    }
    // Looking at the root is allowed and shows only the granted names.
    assert!(dir.stat("").unwrap().is_dir());
    assert!(
        dir.list(".")
            .unwrap()
            .iter()
            .all(|e| e.name != "other-slice.key")
    );
    assert_eq!(
        std::fs::read(shared.join("other-slice.key")).unwrap(),
        b"not yours"
    );
    // A folder without a limit may still name itself.
    let own = slice(&[]).dir("own").unwrap();
    assert!(own.sub("").is_ok() && own.join(".").is_ok());
}
