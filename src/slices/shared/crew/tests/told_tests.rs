//! What the first officer is told of the post in the text the core gets.
use super::*;

/// The text the core is given of each agent: the post is told to whoever holds it, with its files laid.
#[test]
fn the_first_officer_alone_is_told_of_the_post_and_where_its_files_are() {
    super::super::ensure_catalog();
    let docs = app_core::crew_words::DOCS_DIR;
    let files = ["officer.md", "interview.md"].map(|name| format!("{docs}/{name}"));
    let told = |mira: &str, ada: &str| {
        let crew = json!({"members": [
            {"id":"mira", "name":"Mira", "role":mira, "kind":"agent", "prompt":"Keep a log."},
            {"id":"ada", "name":"Ada", "role":ada, "kind":"agent"}
        ]});
        let snapshot = crew_view(&View::new([("shared/crew", &crew)])).unwrap();
        let texts = snapshot.members.iter().map(|member| {
            let text = app_platform::work::standing_instructions(member).unwrap();
            assert!(member["id"] != "mira" || text.contains("Keep a log."), "{text}");
            let line = text.matches("You are the first officer of the ship").count();
            (line, files.iter().filter(|file| text.contains(*file)).count())
        });
        texts.collect::<Vec<_>>()
    };
    assert_eq!(told("Coordinator", "Analyst"), [(1, 2), (0, 0)]);
    // The post is handed over.
    assert_eq!(told("Analyst", "Coordinator"), [(0, 0), (1, 2)]);
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        assert!(!text.is_empty() && text.is_ascii(), "{file} is English");
    }
    let interview = std::fs::read_to_string(&files[1]).unwrap();
    assert!(interview.split_whitespace().count() <= 450);
}
