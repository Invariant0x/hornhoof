package device

import (
	"bytes"
	"context"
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
