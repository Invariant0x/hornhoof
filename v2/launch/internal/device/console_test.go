package device

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func TestSavedClaudeLoginCanBeCheckedAgainWithoutSigningIn(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the provider client runs in the Linux project")
	}
	key := plan.ScopedKey([]byte("fixture"), "claude")
	public, err := plan.PublicKey(key)
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	script := `#!/bin/sh
case "$1 $2" in
  'auth login') echo fixture > "$CLAUDE_CONFIG_DIR/.credentials.json";;
  'auth status') test -s "$CLAUDE_CONFIG_DIR/.credentials.json" && echo '{"loggedIn":true}';;
  *) echo '{"type":"result","is_error":true,"result":"network problem, private-fixture-value"}'; exit 1;;
esac
`
	write := func(dir, s string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, "claude"), []byte(s), 0700); err != nil {
			t.Fatal(err)
		}
	}
	write(dir, script)
	var saved []byte
	save := func(blob []byte) error { saved = blob; return nil }
	err = Console(context.Background(), dir, "claude", public, nil, save)
	if err == nil || !strings.Contains(err.Error(), "connection failed") || strings.Contains(err.Error(), "private-fixture") || len(saved) == 0 || saved[0] != plan.PendingEnvelope {
		t.Fatal("missing saved sign-in or sanitized cause")
	}
	archive, err := plan.OpenBrowser(key, saved)
	if err != nil {
		t.Fatal(err)
	}
	dir = t.TempDir()
	write(dir, strings.Replace(strings.Replace(script, "echo fixture >", "exit 7; echo fixture >", 1), `echo '{"type":"result","is_error":true,"result":"network problem, private-fixture-value"}'; exit 1`, `echo '{"type":"result","is_error":false,"result":"OK"}'`, 1))
	if err := Console(context.Background(), dir, "claude", public, bytes.NewReader(archive), save); err != nil {
		t.Fatal(err)
	}
	if saved[0] != plan.BrowserEnvelope {
		t.Fatal("model access still pending")
	}
}

func TestAntigravityLoginOnly(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the provider client runs in the Linux project")
	}
	key := plan.ScopedKey([]byte("fixture"), "antigravity")
	public, err := plan.PublicKey(key)
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	script := `#!/bin/sh
case "$*" in
  'login --no-browser') echo 'https://accounts.google.com/o/oauth2/auth?state=test'; read answer; test "$answer" = input-test || exit 5; mkdir -p .gemini/antigravity-cli; echo fixture > .gemini/antigravity-cli/oauth.json;;
  'login --status') test -f .gemini/antigravity-cli/oauth.json || exit 3; echo '{"loggedIn":true}';;
  --print*|-p*) echo '{"type":"result","is_error":false,"result":"OK"}';;
  *) echo INTERACTIVE; exit 9;;
esac
`
	if err := os.WriteFile(filepath.Join(dir, "antigravity"), []byte(script), 0700); err != nil {
		t.Fatal(err)
	}
	var out bytes.Buffer
	var sealed []byte
	err = ConsoleSession(context.Background(), dir, "antigravity", public, nil,
		func(b []byte) error { sealed = b; return nil },
		strings.NewReader("input-test\n"), &out)
	if err != nil {
		t.Fatal("login-only session failed:", err)
	}
	if strings.Contains(out.String(), "INTERACTIVE") {
		t.Fatal("TUI was invoked")
	}
	if strings.Contains(out.String(), "input-test") {
		t.Fatal("sanitized input leaked")
	}
	if len(sealed) == 0 {
		t.Fatal("no envelope saved")
	}
	if sealed[0] != plan.BrowserEnvelope {
		t.Fatal("envelope not verified")
	}
	if _, err := plan.OpenBrowser(key, sealed); err != nil {
		t.Fatal("envelope not decryptable:", err)
	}
}

func TestAntigravityProfileScope(t *testing.T) {
	tests := []struct {
		name string
		path string
		want bool
	}{
		{"direct oauth", ".gemini/antigravity-cli/oauth.json", true},
		{"direct jetski", ".gemini/antigravity-cli/jetski_state.pbtxt", true},
		{"direct token", ".config/antigravity/token.json", true},
		{"nested oauth", ".gemini/antigravity-cli/brain/demo/oauth.json", false},
		{"nested cache", ".config/antigravity/cache/secret.json", false},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, keep := profileEntry("antigravity", tt.path)
			if got != tt.want || keep != tt.want {
				t.Errorf("profileEntry(%q) = %v (keep %v), want %v", tt.path, got, keep, tt.want)
			}
		})
	}
}

func TestAntigravityMixedProfile(t *testing.T) {
	var buf bytes.Buffer
	gw := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gw)
	for _, f := range []struct {
		name string
		body string
	}{
		{".gemini/antigravity-cli/oauth.json", "x"},
		{".gemini/antigravity-cli/brain/demo/token.txt", "y"},
	} {
		if err := tw.WriteHeader(&tar.Header{Name: f.name, Size: int64(len(f.body)), Mode: 0600}); err != nil {
			t.Fatal(err)
		}
		if _, err := tw.Write([]byte(f.body)); err != nil {
			t.Fatal(err)
		}
	}
	if err := tw.Close(); err != nil {
		t.Fatal(err)
	}
	if err := gw.Close(); err != nil {
		t.Fatal(err)
	}
	home := t.TempDir()
	if err := restoreConsole(home, "antigravity", bytes.NewReader(buf.Bytes())); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(home, ".gemini/antigravity-cli/oauth.json")); err != nil {
		t.Fatal("top-level oauth missing:", err)
	}
	if _, err := os.Stat(filepath.Join(home, ".gemini/antigravity-cli/brain")); !os.IsNotExist(err) {
		t.Error("brain directory should not exist")
	}
}

func TestRejectedWeeklyLimitKeepsAConfirmedConnection(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("runs inside the Linux project")
	}
	key := plan.ScopedKey([]byte("fixture"), "claude")
	public, err := plan.PublicKey(key)
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	script := `#!/bin/sh
case "$1 $2" in
 'auth login') echo fixture > "$CLAUDE_CONFIG_DIR/.credentials.json";;
 'auth status') echo '{"loggedIn":true}';;
 *) echo '{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"seven_day","resetsAt":1797145200}}'
    echo '{"type":"result","is_error":true,"result":"usage exhausted"}'; exit 1;;
esac
`
	if err = os.WriteFile(filepath.Join(dir, "claude"), []byte(script), 0700); err != nil {
		t.Fatal(err)
	}
	var saved []byte
	err = Console(context.Background(), dir, "claude", public, nil, func(b []byte) error { saved = b; return nil })
	if err != nil || len(saved) == 0 || saved[0] == plan.PendingEnvelope {
		t.Fatalf("signed-in, limited account was not connected: %v", err)
	}
	if _, err = plan.OpenBrowser(key, saved); err != nil {
		t.Fatal(err)
	}
}

func TestExpiredUsageLogin(t *testing.T) {
	dir := t.TempDir()
	creds := `{"claudeAiOauth":{"accessToken":"local-test","expiresAt":1}}`
	if err := os.WriteFile(filepath.Join(dir, ".credentials.json"), []byte(creds), 0600); err != nil {
		t.Fatal(err)
	}
	cl := client{home: dir}
	_, err := cl.claudeRates(context.Background())
	if err == nil || !errors.Is(err, ErrUsageLogin) {
		t.Fatal("expected ErrUsageLogin")
	}
	if strings.Contains(err.Error(), "local-test") {
		t.Fatal("credential leaked")
	}
}
