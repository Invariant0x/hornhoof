package device

import "testing"

func TestDevicePromptOnlyLinksToTheSelectedProvider(t *testing.T) {
	for _, tc := range []struct {
		id, link, code string
		ok             bool
	}{
		{"codex", "https://auth.openai.com/codex/device", "TEST-CODE", true},
		{"kimi", "https://www.kimi.ai/code/authorize?user_code=TEST-CODE", "TEST-CODE", true},
		{"kimi", "https://kimi.ai.example.net/login", "TEST-CODE", false},
		{"codex", "https://auth.openai.com@example.com/codex/device", "TEST-CODE", false},
		{"codex", "https://auth.openai.com/codex/device", "", false},
	} {
		_, err := challenge(tc.id, tc.link, tc.code)
		if (err == nil) != tc.ok {
			t.Errorf("unexpected prompt validation for %s", tc.id)
		}
	}
}
