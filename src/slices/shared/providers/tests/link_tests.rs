use super::*;

#[test]
fn only_the_official_form_of_each_providers_link_is_taken() {
    for (length, shown) in [(43, false), (44, true), (45, true), (46, false)] {
        let link = format!("{CLAUDE}{}", "x".repeat(length));
        assert_eq!(official("claude", &link, None), shown, "{length}");
    }
    let claude = format!("{CLAUDE}{}", "x".repeat(45));
    assert!(!official("claude", &claude.replace("claude.ai", "claude.ai.example.test"), None));
    assert!(!official("claude", &format!("{claude}#other"), None));
    assert!(official("codex", CODEX, Some("AB12-CD34")));
    assert!(!official("codex", CODEX, Some("AB 12")));
    assert!(!official("codex", &format!("{CODEX}?x=1"), Some("AB12-CD34")));
    assert!(official("kimi", "https://www.kimi.com/device?u=1", Some("ABCD")));
    for bad in [
        "https://kimi.com.evil.test/device",
        "https://user@kimi.com/device",
        "https://kimi.com:444/device",
        "http://kimi.com/device",
    ] {
        assert!(!official("kimi", bad, Some("ABCD")), "{bad}");
    }
    assert!(official("antigravity", "https://accounts.google.com/o/oauth2/auth?state=1", None));
    assert!(!official("antigravity", "https://accounts.google.com/o/oauth2/auth", None));
    assert!(!official("antigravity", "https://google.example/o/oauth2/auth?state=1", None));
    assert!(!official("opencode", CODEX, None));
    let grok = "https://accounts.x.ai/oauth2/device?user_code=SZB8-YM92";
    assert!(official("grok", grok, Some("SZB8-YM92")));
    assert!(!official("grok", grok, None));
    for bad in [
        "https://accounts.x.ai.evil.test/oauth2/device?user_code=SZB8-YM92",
        "https://accounts.x.ai/sign-in",
        "http://accounts.x.ai/oauth2/device?user_code=SZB8-YM92",
    ] {
        assert!(!official("grok", bad, Some("SZB8-YM92")), "{bad}");
    }
}
