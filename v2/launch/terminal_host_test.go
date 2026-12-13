package main

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestTerminalHost(t *testing.T) {
	host := terminalHost{
		dir:  t.TempDir(),
		work: "/tmp/work",
		env:  []string{"HOME=/tmp/private"},
	}

	// Verify command builds correct tmux invocation.
	cmd := host.command(context.Background(), "has-session", "-t", "orchestrator")
	if cmd.Path != "/usr/bin/tmux" {
		t.Fatalf("expected /usr/bin/tmux, got %s", cmd.Path)
	}
	if cmd.Dir != "/tmp/work" {
		t.Fatalf("expected /tmp/work, got %s", cmd.Dir)
	}
	args := strings.Join(cmd.Args, " ")
	if !strings.Contains(args, "has-session") || !strings.Contains(args, "-t") || !strings.Contains(args, "orchestrator") {
		t.Fatalf("unexpected args: %v", cmd.Args)
	}

	// Verify environment is correctly scoped.
	env := cmd.Env
	found := false
	for _, e := range env {
		if e == "HOME=/tmp/private" {
			found = true
		}
	}
	if !found {
		t.Fatalf("expected HOME=/tmp/private in env, got %v", env)
	}

	// Verify start rejects relative path before creating tmux.conf.
	err := host.start(context.Background(), terminalSize(80, 24), []string{"relative", "arg"})
	if err == nil {
		t.Fatal("expected error for relative path, got nil")
	}

	// Verify tmux.conf was not created.
	confPath := filepath.Join(host.dir, "tmux.conf")
	if _, statErr := os.Stat(confPath); statErr == nil {
		t.Fatal("tmux.conf should not exist after rejected start")
	}
}
