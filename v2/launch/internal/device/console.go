package device

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func ConsoleProvider(id string) bool { return id == "claude" || id == "antigravity" }
func PrepareConsole(ctx context.Context, store Store, dir, id string) error {
	if !ConsoleProvider(id) {
		return errors.New("unknown terminal client")
	}
	_, err := executable(ctx, store, dir, id)
	return err
}
func Console(ctx context.Context, dir, id string, public []byte) ([]byte, error) {
	c := client{home: filepath.Join(dir, "home"), bin: filepath.Join(dir, id)}
	if err := os.Mkdir(c.home, 0700); err != nil {
		return nil, err
	}
	var args []string
	if id == "claude" {
		args = []string{"auth", "login"}
	} else {
		fmt.Println("Choose your Google account in Antigravity. Finish setup, then use /quit to return to Hornhoof.")
	}
	cmd := c.command(ctx, args...)
	cmd.Env = append(cmd.Env, "TERM=xterm-256color", "CLAUDE_CONFIG_DIR="+c.home, "DISABLE_AUTOUPDATER=1", "AGY_CLI_DISABLE_AUTO_UPDATE=true")
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	if err := cmd.Run(); err != nil {
		return nil, errors.New("the provider did not complete sign-in")
	}
	fmt.Println("Checking a short model reply...")
	check, cancel := context.WithTimeout(ctx, 90*time.Second)
	defer cancel()
	args = []string{"-p", "Reply OK.", "--tools", "", "--no-session-persistence"}
	if id == "antigravity" {
		args = []string{"--print", "Reply OK.", "--print-timeout", "90s"}
	}
	probe := c.command(check, args...)
	probe.Env = cmd.Env
	var reply confirmation
	probe.Stdout = &reply
	if err := probe.Run(); err != nil || !reply.nonempty {
		return nil, errors.New("the provider did not answer the model check")
	}
	archive, err := profile(c.home, id)
	if err != nil {
		return nil, err
	}
	return plan.SealBrowser(public, archive)
}
