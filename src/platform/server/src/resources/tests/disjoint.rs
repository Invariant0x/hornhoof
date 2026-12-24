use super::*;

// ---- grants of different slices never meet ----------------------------------------------------------------------

pub(super) fn rule(
    slice: &str,
    root: Root,
    sub: &str,
    write: bool,
    only: &[&str],
    fallback: Option<Root>,
) -> rules::Rule {
    rules::Rule {
        slice: slice.to_owned(),
        name: "x".to_owned(),
        root,
        sub: sub.to_owned(),
        write,
        only: only.iter().map(|n| (*n).to_owned()).collect(),
        fallback,
    }
}

fn ids() -> Vec<String> {
    [
        "providers",
        "public-link",
        "machines",
        "task-copies",
        "canon-approval",
        "hulls",
        "settings",
    ]
    .iter()
    .map(|n| format!("shared/{n}"))
    .collect()
}

pub(super) fn disjoint(rules: &[rules::Rule]) -> Result<(), String> {
    rules::check_disjoint(&ids(), rules, &prefix_of)
}

pub(super) fn real_world() -> Vec<rules::Rule> {
    vec![
        rule("shared/providers", Root::Data, "provider", true, &[], None),
        rule(
            "shared/providers",
            Root::Private,
            "provider",
            true,
            &[],
            Some(Root::Data),
        ),
        rule(
            "shared/providers",
            Root::Private,
            "agent-runtime",
            true,
            &[],
            Some(Root::Data),
        ),
        rule(
            "shared/public-link",
            Root::Private,
            "",
            true,
            &["public-link.key", "public-link-run"],
            None,
        ),
        rule("shared/machines", Root::OwnPrivate, "", true, &[], None),
        rule("shared/task-copies", Root::Own, "git", true, &[], None),
        rule(
            "shared/canon-approval",
            Root::System,
            "canon",
            true,
            &[],
            None,
        ),
        rule(
            "shared/canon-approval",
            Root::System,
            "evidence",
            false,
            &[],
            None,
        ),
        rule("shared/hulls", Root::Data, "hulls", false, &[], None),
        rule("shared/hulls", Root::Hulls, "", false, &[], None),
    ]
}

#[test]
fn the_grants_the_host_makes_today_do_not_meet() {
    disjoint(&real_world()).unwrap();
}

#[test]
fn a_name_limit_narrows_a_shared_root_to_the_names_it_lists() {
    let mut world = real_world();
    // Another slice limited to other names of the same private root is fine; one asking for a listed name is not.
    world.push(rule(
        "shared/settings",
        Root::Private,
        "",
        true,
        &["other.key"],
        None,
    ));
    disjoint(&world).unwrap();
    world.push(rule(
        "shared/settings",
        Root::Private,
        "public-link.key",
        false,
        &[],
        None,
    ));
    assert!(disjoint(&world).unwrap_err().contains("same place"));
}

#[test]
fn reading_what_another_slice_keeps_is_refused_as_writing_it_is() {
    for write in [true, false] {
        for (root, sub) in [
            (Root::Private, "provider"),
            (Root::Private, "agent-runtime"),
            (Root::Data, "provider"),
            (Root::Private, "provider/profiles"),
        ] {
            let mut world = real_world();
            world.push(rule("shared/settings", root, sub, write, &[], None));
            assert!(disjoint(&world).is_err(), "{root:?}/{sub} write={write}");
        }
    }
}

#[test]
fn a_slice_cannot_be_given_the_own_folders_of_another() {
    for (root, sub) in [
        (Root::Data, "task-copies"),
        (Root::Data, "task-copies/git"),
        (Root::Private, "machines"),
        (Root::Own, ""),
    ] {
        let mut world = real_world();
        let slice = if root == Root::Own {
            "shared/settings"
        } else {
            "shared/hulls"
        };
        world.retain(|r| r.slice != slice);
        world.push(rule(slice, root, sub, false, &[], None));
        let outcome = disjoint(&world);
        // `Own` of settings is its own: fine. Every other pair here reaches another slice's folder.
        assert_eq!(
            outcome.is_ok(),
            root == Root::Own,
            "{root:?}/{sub}: {outcome:?}"
        );
    }
}

#[test]
fn the_fallback_place_counts_as_a_place_of_its_own() {
    let mut world = real_world();
    world.push(rule(
        "shared/settings",
        Root::Data,
        "agent-runtime",
        false,
        &[],
        None,
    ));
    assert!(disjoint(&world).unwrap_err().contains("fallback"));
}

#[test]
fn two_slices_with_one_storage_prefix_meet_in_their_own_folders() {
    let slices = vec!["shared/a-b".to_owned(), "directions/a/b".to_owned()];
    assert!(rules::check_disjoint(&slices, &[], &prefix_of).is_err());
}

#[test]
fn the_platform_checks_the_grants_it_was_given_through_its_own_types() {
    static MINE: &[Grant] = &[Grant {
        name: "d",
        root: Root::Data,
        sub: "provider",
        write: true,
        only: &[],
        fallback: None,
    }];
    static YOURS: &[Grant] = &[Grant {
        name: "d",
        root: Root::Data,
        sub: "provider",
        write: false,
        only: &[],
        fallback: None,
    }];
    assert!(check_disjoint(&[("shared/a", MINE), ("shared/b", &[])]).is_ok());
    assert!(check_disjoint(&[("shared/a", MINE), ("shared/b", YOURS)]).is_err());
}

#[test]
fn a_bad_grant_is_refused_by_its_own_rules() {
    let check = |r: rules::Rule| rules::check_grant(&r);
    assert!(check(rule("s", Root::Data, "", true, &[], None)).is_err());
    assert!(
        check(rule("s", Root::Private, "", true, &[], None)).is_err(),
        "a whole shared root needs only"
    );
    assert!(check(rule("s", Root::System, "", false, &[], None)).is_err());
    assert!(check(rule("s", Root::Private, "", true, &["a/b"], None)).is_err());
    assert!(check(rule("s", Root::Private, "", true, &["a", "a"], None)).is_err());
    assert!(check(rule("s", Root::Own, "../x", true, &[], None)).is_err());
    assert!(check(rule("s", Root::Own, "/x", true, &[], None)).is_err());
    assert!(check(rule("s", Root::Own, "a//b", true, &[], None)).is_err());
    assert!(check(rule("s", Root::Own, "a/./b", true, &[], None)).is_err());
    assert!(check(rule("s", Root::Own, "", true, &[], Some(Root::Data))).is_err());
    assert!(
        check(rule(
            "s",
            Root::Private,
            "k",
            true,
            &[],
            Some(Root::Private)
        ))
        .is_err()
    );
    assert!(check(rule("s", Root::Private, "k", true, &[], Some(Root::Data))).is_ok());
    assert!(check(rule("s", Root::Own, "", true, &[], None)).is_ok());
    assert!(check(rule("s", Root::Hulls, "", false, &[], None)).is_ok());
    assert!(check(rule("s", Root::Hulls, "", true, &[], None)).is_err());
}
