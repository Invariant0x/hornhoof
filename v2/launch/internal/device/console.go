package device

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func PrepareConsole(ctx context.Context, store Store, dir, connectionID string) error {
	if plan.LoginMethod(connectionID) != plan.ConsoleLogin {
		return errors.New("unknown terminal client")
	}
	_, err := Executable(ctx, store, dir, plan.ProviderID(connectionID))
	return err
}

func restoreConsole(home, id string, src io.Reader) error {
	gz, err := gzip.NewReader(io.LimitReader(src, plan.MaxProfile))
	if err != nil {
		return err
	}
	defer gz.Close()
	tr := tar.NewReader(io.LimitReader(gz, 2*plan.MaxProfile))
	var total int64
	var credential bool
	for {
		h, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			return err
		}
		rel := strings.TrimPrefix(h.Name, "./")
		auth, keep := profileEntry(id, rel)
		if !keep {
			continue
		}
		total += h.Size
		if !fs.ValidPath(rel) || !filepath.IsLocal(rel) || h.Typeflag != tar.TypeReg || total > plan.MaxProfile {
			return errors.New("invalid credential archive")
		}
		dest := filepath.Join(home, rel)
		if err = os.MkdirAll(filepath.Dir(dest), 0700); err != nil {
			return err
		}
		f, err := os.OpenFile(dest, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
		if err != nil {
			return err
		}
		_, err = io.CopyN(f, tr, h.Size)
		if err = errors.Join(err, f.Close()); err != nil {
			return err
		}
		credential = credential || auth
	}
	if !credential {
		return errors.New("the saved profile contains no credentials")
	}
	return nil
}

// Keep provider text in memory. Error output can contain sign-in links or account data.
type probeOutput struct {
	prefix   []byte
	nonempty bool
}

func (out *probeOutput) Write(p []byte) (int, error) {
	out.nonempty = out.nonempty || len(bytes.TrimSpace(p)) > 0
	n := min(len(p), 8192-len(out.prefix))
	out.prefix = append(out.prefix, p[:n]...)
	return len(p), nil
}
func checkConsole(ctx context.Context, c client, id string, env []string) error {
	check, cancel := context.WithTimeout(ctx, 90*time.Second)
	defer cancel()
	args := []string{"-p", "Reply OK.", "--tools", "", "--no-session-persistence", "--output-format", "stream-json", "--verbose"}
	if id == "antigravity" {
		args = []string{"--print", "Reply OK.", "--print-timeout", "90s"}
	}
	probe := c.command(check, args...)
	probe.Env = env
	var out, diag probeOutput
	probe.Stderr = &diag
	var err error
	if id == "claude" {
		err = claudeReply(probe, &out)
	} else {
		probe.Stdout = &out
		err = probe.Run()
	}
	var limit *plan.UsageLimit
	if check.Err() == nil && errors.As(err, &limit) {
		return limit
	}
	if err == nil && out.nonempty {
		return nil
	}
	reason := "the provider did not return a model reply"
	msg := strings.ToLower(string(out.prefix) + " " + string(diag.prefix))
	switch {
	case check.Err() != nil:
		reason = "the model check timed out or was cancelled"
	case strings.Contains(msg, "usage limit") || strings.Contains(msg, "rate limit") || strings.Contains(msg, "hit your limit") || strings.Contains(msg, "429"):
		reason = "the provider reported a usage limit"
	case strings.Contains(msg, "credit") || strings.Contains(msg, "billing"):
		reason = "the provider reported a billing or credit limit"
	case strings.Contains(msg, "not logged in") || strings.Contains(msg, "401") || strings.Contains(msg, "403") || strings.Contains(msg, "not authorized"):
		reason = "the provider denied model access"
	case strings.Contains(msg, "network") || strings.Contains(msg, "connection") || strings.Contains(msg, "certificate"):
		reason = "the provider connection failed"
	case strings.Contains(msg, "model") && (strings.Contains(msg, "not found") || strings.Contains(msg, "access")):
		reason = "the account cannot use the requested model"
	}
	if err != nil {
		return fmt.Errorf("%s (%w)", reason, err)
	}
	return errors.New(reason)
}
func Console(ctx context.Context, dir, connectionID string, public []byte, restored io.Reader, save func([]byte) error) error {
	return ConsoleSession(ctx, dir, connectionID, public, restored, save, os.Stdin, os.Stdout)
}

func ConsoleSession(ctx context.Context, dir, connectionID string, public []byte, restored io.Reader, save func([]byte) error, input io.Reader, output io.Writer) error {
	if plan.LoginMethod(connectionID) != plan.ConsoleLogin {
		return errors.New("unknown terminal client")
	}
	id := plan.ProviderID(connectionID)
	c := client{home: filepath.Join(dir, "home"), bin: filepath.Join(dir, id)}
	if err := os.Mkdir(c.home, 0700); err != nil {
		return err
	}
	var args []string
	if id == "claude" {
		args = []string{"auth", "login"}
	} else if id == "antigravity" {
		args = []string{"login", "--no-browser"}
	}
	cmd := c.command(ctx, args...)
	cmd.Env = append(cmd.Env, "TERM=xterm-256color", "CLAUDE_CONFIG_DIR="+c.home, "DISABLE_AUTOUPDATER=1", "AGY_CLI_DISABLE_AUTO_UPDATE=true")
	if restored != nil {
		if err := restoreConsole(c.home, id, restored); err != nil {
			return err
		}
	} else {
		cmd.Stdin, cmd.Stdout, cmd.Stderr = input, output, output
		if err := cmd.Run(); err != nil {
			return errors.New("the provider did not complete sign-in")
		}
	}
	if id == "antigravity" {
		status := c.command(ctx, "login", "--status")
		status.Env = cmd.Env
		if err := status.Run(); err != nil {
			return errors.New("the provider did not confirm an active sign-in")
		}
	}
	if id == "claude" {
		status := c.command(ctx, "auth", "status", "--json")
		status.Env = cmd.Env
		raw, err := status.Output()
		var account struct{ LoggedIn bool }
		if err != nil || json.Unmarshal(raw, &account) != nil || !account.LoggedIn {
			return errors.New("Claude did not confirm an active sign-in")
		}
	}
	seal := func(sealer func([]byte, []byte) ([]byte, error)) error {
		archive, err := profile(c.home, id)
		if err != nil {
			return err
		}
		blob, err := sealer(public, plan.BindProfile(connectionID, archive))
		if err != nil {
			return err
		}
		return save(blob)
	}
	if id == "claude" && restored == nil {
		if err := seal(plan.SealPending); err != nil {
			return err
		}
		fmt.Fprintln(output, "Claude sign-in confirmed. Any existing connection is preserved during verification.")
	}
	fmt.Fprintln(output, "Checking a short model reply...")
	if err := checkConsole(ctx, c, id, cmd.Env); err != nil {
		var limit *plan.UsageLimit
		if errors.As(err, &limit) {
			if err := seal(func(public, archive []byte) ([]byte, error) { return plan.SealLimited(public, archive, *limit) }); err != nil {
				return err
			}
			fmt.Fprintln(output, "Claude connected. Model access is temporarily limited.")
			if limit.ResetsAt > 0 {
				fmt.Fprintln(output, "Provider reset:", time.Unix(limit.ResetsAt, 0).UTC().Format(time.RFC1123))
			}
			return nil
		}
		if id == "claude" {
			return fmt.Errorf("%w. Run the verification command shown in the wizard to check the saved sign-in", err)
		}
		return err
	}
	if err := seal(plan.SealBrowser); err != nil {
		return err
	}
	fmt.Fprintln(output, "Connection verified and saved. Return to Hornhoof.")
	return nil
}

// withProfile creates a temporary directory, restores credentials from the archive,
// and calls run with a prepared client. The temporary directory is always cleaned up.
func withProfile(ctx context.Context, store Store, id string, archive io.Reader, run func(client) error) error {
	dir, err := os.MkdirTemp("", "hornhoof-profile-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(dir)

	home := filepath.Join(dir, "home")
	if err := os.Mkdir(home, 0700); err != nil {
		return err
	}

	if err := restoreConsole(home, id, archive); err != nil {
		return err
	}

	c := client{home: home}
	if id != "claude" {
		bin, err := Executable(ctx, store, dir, id)
		if err != nil {
			return err
		}
		c.bin = bin
	}

	return run(c)
}

// ReadRates reads quota information from a provider profile archive.
// It uses a private temporary directory, restores only credentials,
// queries rate limits, and cleans up. No model turns or session are created.
func ReadRates(ctx context.Context, store Store, id string, archive io.Reader) (RateSnapshot, error) {
	switch id {
	case "codex", "claude", "antigravity":
	default:
		return RateSnapshot{}, errors.New("unknown provider")
	}

	var snap RateSnapshot
	err := withProfile(ctx, store, id, archive, func(c client) error {
		var err error
		switch id {
		case "codex":
			snap, err = c.codexRates(ctx)
		case "antigravity", "claude":
			snap, err = c.consoleRates(ctx, id)
		}
		return err
	})
	if err != nil {
		return RateSnapshot{}, err
	}
	if len(snap.Windows) == 0 {
		return RateSnapshot{}, errors.New("rate limits unavailable")
	}
	return snap, nil
}

// ReadOptions reads available model options from a provider profile archive.
// It uses a private temporary directory, restores only credentials,
// queries model options, and cleans up. No model turns or session are created.
func ReadOptions(ctx context.Context, store Store, id string, archive io.Reader) ([]ModelOption, error) {
	if id != "antigravity" && id != "codex" {
		return nil, errors.New("unknown provider")
	}

	var opts []ModelOption
	err := withProfile(ctx, store, id, archive, func(c client) error {
		var err error
		opts, err = c.listOptions(ctx, id)
		return err
	})
	if err != nil {
		return nil, err
	}
	return opts, nil
}

// SessionRates reads quota information from an already prepared client.
// It returns the rate snapshot and a temporary profile archive for sealing.
func SessionRates(ctx context.Context, dir, id string) (RateSnapshot, []byte, error) {
	if id != "claude" && id != "antigravity" {
		return RateSnapshot{}, nil, errors.New("unknown provider")
	}
	c := client{home: filepath.Join(dir, "home"), bin: filepath.Join(dir, id)}
	ctx, cancel := context.WithTimeout(ctx, 6*time.Second)
	defer cancel()
	snap, err := c.consoleRates(ctx, id)
	if err != nil {
		return RateSnapshot{}, nil, err
	}
	archive, err := profile(c.home, id)
	if err != nil {
		return RateSnapshot{}, nil, err
	}
	return snap, archive, nil
}

func (c client) consoleRates(ctx context.Context, id string) (RateSnapshot, error) {
	if id == "claude" {
		return c.claudeRates(ctx)
	}
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	cmd := c.command(ctx, "--print=/usage", "--output-format", "json")
	cmd.Env = append(cmd.Env, "DISABLE_AUTOUPDATER=1", "AGY_CLI_DISABLE_AUTO_UPDATE=true")
	out, err := cmd.Output()
	if err != nil {
		return RateSnapshot{}, errors.New("antigravity usage query failed")
	}
	return antigravityWindows(out), nil
}

// ErrUsageLogin signals that stored credentials have expired and the user must sign in again.
var ErrUsageLogin = errors.New("sign in again to read usage")

func (c client) claudeRates(ctx context.Context) (RateSnapshot, error) {
	credPath := filepath.Join(c.home, ".credentials.json")
	data, err := os.ReadFile(credPath)
	if err != nil {
		return RateSnapshot{}, errors.New("claude credentials unavailable")
	}
	var creds struct {
		ClaudeAiOauth *struct {
			AccessToken string `json:"accessToken"`
			ExpiresAt   int64  `json:"expiresAt"`
		} `json:"claudeAiOauth"`
	}
	if err := json.Unmarshal(data, &creds); err != nil || creds.ClaudeAiOauth == nil {
		return RateSnapshot{}, errors.New("claude credentials unavailable")
	}
	token := creds.ClaudeAiOauth.AccessToken
	if token == "" || creds.ClaudeAiOauth.ExpiresAt <= 0 {
		return RateSnapshot{}, errors.New("claude credentials unavailable")
	}
	if creds.ClaudeAiOauth.ExpiresAt > 0 && creds.ClaudeAiOauth.ExpiresAt <= time.Now().UnixMilli() {
		return RateSnapshot{}, ErrUsageLogin
	}

	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, "https://api.anthropic.com/api/oauth/usage", nil)
	if err != nil {
		return RateSnapshot{}, errors.New("claude usage request failed")
	}
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("anthropic-beta", "oauth-2025-04-20")
	req.Header.Set("Accept", "application/json")

	hc := &http.Client{
		Timeout: 5 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
	resp, err := hc.Do(req)
	if err != nil {
		return RateSnapshot{}, errors.New("claude usage request failed")
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusUnauthorized {
		return RateSnapshot{}, ErrUsageLogin
	}
	if resp.StatusCode != http.StatusOK {
		return RateSnapshot{}, errors.New("claude usage request failed")
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return RateSnapshot{}, errors.New("claude usage response failed")
	}
	return claudeWindows(body), nil
}
