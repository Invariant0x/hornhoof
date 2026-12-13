package main

import (
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
	"github.com/creack/pty"
)

type terminalHost struct {
	dir  string
	work string
	env  []string
}

func openCodeHost(s *opencode.Session) terminalHost {
	return terminalHost{dir: s.Dir, work: s.Workspace(), env: s.ClientEnv()}
}

func (h terminalHost) command(ctx context.Context, args ...string) *exec.Cmd {
	base := []string{"-u", "-S", filepath.Join(h.dir, "terminal.sock"), "-f", filepath.Join(h.dir, "tmux.conf")}
	cmd := exec.CommandContext(ctx, "/usr/bin/tmux", append(base, args...)...)
	cmd.Dir = h.work
	cmd.Env = slices.Clone(h.env)
	return cmd
}

func (h terminalHost) start(ctx context.Context, size *pty.Winsize, argv []string) error {
	if size == nil {
		return fmt.Errorf("terminalHost: size is nil")
	}
	if len(argv) < 2 {
		return fmt.Errorf("terminalHost: argv must have at least 2 elements")
	}
	if !filepath.IsAbs(argv[0]) {
		return fmt.Errorf("terminalHost: argv[0] must be absolute")
	}
	for _, a := range argv {
		if strings.ContainsRune(a, 0) {
			return fmt.Errorf("terminalHost: argument contains NUL")
		}
	}
	config := "set -g status off\nset -g prefix None\nunbind -a\nset -g escape-time 0\nset -g default-terminal tmux-256color\nset -g history-limit 5000\n"
	if err := os.WriteFile(filepath.Join(h.dir, "tmux.conf"), []byte(config), 0600); err != nil {
		return err
	}
	return h.command(ctx, append([]string{"new-session", "-d", "-s", "orchestrator", "-x", strconv.Itoa(int(size.Cols)), "-y", strconv.Itoa(int(size.Rows))}, argv...)...).Run()
}

func (h terminalHost) attach(ctx context.Context, size *pty.Winsize) (*exec.Cmd, *os.File, error) {
	cmd := h.command(ctx, "attach-session", "-t", "orchestrator")
	f, err := pty.StartWithSize(cmd, size)
	return cmd, f, err
}
