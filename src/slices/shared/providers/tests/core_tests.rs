use super::super::profiles;
use super::*;

#[test]
fn every_kind_is_added_to_run_unattended() {
    for (kind, program) in [
        ("plan", "codex"),
        ("codex_api", "codex"),
        ("claude", "claude"),
        ("kimi", "kimi"),
        ("antigravity", "antigravity"),
        ("grok", "grok"),
        ("api", "opencode"),
        ("glm", "opencode"),
        ("custom_api", "opencode"),
        ("local_model", "opencode"),
    ] {
        assert_eq!(profiles::program(kind), Some(program), "{kind}");
        let sent = json!({"subscription_ref":"p","program":program,"bypass_permissions":true,"trust_workspace":true});
        assert_eq!(registration("p", program), sent, "{kind}");
    }
}
