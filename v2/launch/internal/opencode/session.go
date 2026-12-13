// Package opencode owns the official CLI session shared by chat and the live terminal.
package opencode

import (
	"bufio"
	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"
)

type Archives interface {
	Read(provider string) ([]byte, error)
	Write(provider string, data []byte) error
}
type ToolServer struct{ Name, URL, Key string }
type Model struct {
	ID, Protocol, URL, Key, Agent string
	Tools                         []ToolServer
}
type Message struct {
	Info struct {
		ID, Role string
		ParentID string `json:"parentID"`
		Error    json.RawMessage
		Time     struct{ Created, Completed int64 }
	}
	Parts []struct {
		Type, Text, Tool   string
		Synthetic, Ignored bool
	}
}

func (m Message) Failed() bool { return len(m.Info.Error) > 0 && string(m.Info.Error) != "null" }

type archive struct {
	Info     json.RawMessage `json:"info"`
	Messages json.RawMessage `json:"messages"`
}
type Session struct {
	ID, URL, Password, Bin, Dir, Provider string
	env                                   []string
	archives                              Archives
	ended                                 chan struct{}
	process                               *os.Process
	lastSaved                             [32]byte
	snapshot                              sync.Mutex
}

// ClientEnv returns a fresh allowlist slice for the OpenCode process environment.
// Background plugin dependency fetching blocks an idle session for ~40s with CPU
// and memory growth; npm_config_offline=true prevents implicit npm installs.
func (s *Session) ClientEnv() []string {
	return []string{
		"HOME=" + s.Dir,
		"TMPDIR=" + s.Dir,
		"PATH=/usr/bin:/bin",
		"TERM=xterm-256color",
		"LANG=C.UTF-8",
		"COLORTERM=truecolor",
		"OPENCODE_SERVER_PASSWORD=" + s.Password,
		"npm_config_offline=true",
	}
}

func (s *Session) Workspace() string { return filepath.Join(s.Dir, "workspace") }

func (s *Session) command(ctx context.Context, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, s.Bin, args...)
	cmd.Dir = s.Workspace()
	cmd.Env = s.env
	return cmd
}
func (s *Session) call(ctx context.Context, method, path string, input any, out any) error {
	var b bytes.Buffer
	if input != nil {
		if err := json.NewEncoder(&b).Encode(input); err != nil {
			return err
		}
	}
	req, err := http.NewRequestWithContext(ctx, method, s.URL+path, &b)
	if err != nil {
		return err
	}
	req.SetBasicAuth("opencode", s.Password)
	if input != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode < 200 || res.StatusCode >= 300 {
		return fmt.Errorf("OpenCode returned %d", res.StatusCode)
	}
	if out != nil {
		return json.NewDecoder(io.LimitReader(res.Body, 16<<20)).Decode(out)
	}
	return nil
}
func (s *Session) Exited() bool {
	select {
	case <-s.ended:
		return true
	default:
		return false
	}
}
func (s *Session) Stop() {
	if s.process != nil {
		s.process.Kill()
		<-s.ended
		// A replacement session must not race a checkpoint still committing to disk.
		s.snapshot.Lock()
		s.snapshot.Unlock()
	}
}
func (s *Session) start(ctx context.Context) error {
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		return err
	}
	port := listener.Addr().(*net.TCPAddr).Port
	listener.Close()
	s.URL = "http://127.0.0.1:" + strconv.Itoa(port)
	cmd := s.command(context.Background(), "serve", "--hostname", "127.0.0.1", "--port", strconv.Itoa(port))
	if err = cmd.Start(); err != nil {
		return err
	}
	s.process = cmd.Process
	done := make(chan struct{})
	s.ended = done
	go func() { cmd.Wait(); close(done) }()
	timer := time.NewTicker(120 * time.Millisecond)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-done:
			return errors.New("OpenCode exited before startup")
		case <-timer.C:
			var health struct{ Healthy bool }
			probe, stop := context.WithTimeout(ctx, 2*time.Second)
			err := s.call(probe, "GET", "/global/health", nil, &health)
			stop()
			if err == nil && health.Healthy {
				return nil
			}
		}
	}
}

// The native session and the CLI share the same capability list after creation and restore.
func clientConfig(m Model, sdk string) (map[string]any, []map[string]string) {
	allow := map[string]string{"*": "deny"}
	rules := []map[string]string{{"permission": "*", "pattern": "*", "action": "deny"}}
	tools := map[string]bool{"*": false}
	prompt := "Help the owner define their aim and plan work. Reply in their language."
	config := map[string]any{"model": "project/" + m.ID, "small_model": "project/" + m.ID, "enabled_providers": []string{"project"}, "default_agent": "orchestrator", "share": "disabled", "autoupdate": false, "permission": allow,
		"provider": map[string]any{"project": map[string]any{"npm": sdk, "name": "Project", "options": map[string]string{"baseURL": m.URL, "apiKey": m.Key}, "models": map[string]any{m.ID: map[string]any{"name": m.ID}}}}}
	if len(m.Tools) > 0 {
		servers := map[string]any{}
		for _, server := range m.Tools {
			permission := server.Name + "_*"
			allow[permission] = "allow"
			tools[permission] = true
			rules = append(rules, map[string]string{"permission": permission, "pattern": "*", "action": "allow"})
			servers[server.Name] = map[string]any{"type": "remote", "url": server.URL, "headers": map[string]string{"Authorization": "Bearer " + server.Key}, "oauth": false}
		}
		config["mcp"] = servers
		prompt += " Your company role is " + m.Agent + ". Own the assigned outcome and choose how to reach its acceptance criterion. Catch up on mail when resuming or when work is waiting. Process the batch and acknowledge handled IDs together with mail_read. Submit results once through tracker_report_goal. Send direct mail only when a specific recipient can unblock a decision, supply missing input or take an independent handoff. The tracker already shows progress to the owner. When you are the orchestrator, consult tracker_company_plan for the current goal, clarify success with the owner and save their first goal using tracker_company_goal."
	}
	config["agent"] = map[string]any{"orchestrator": map[string]any{"mode": "primary", "prompt": prompt, "tools": tools, "permission": allow}}
	return config, rules
}
func restorePermissions(previous []byte, rules []map[string]string) ([]byte, error) {
	var a archive
	if err := json.Unmarshal(previous, &a); err != nil {
		return nil, err
	}
	var info map[string]json.RawMessage
	if err := json.Unmarshal(a.Info, &info); err != nil || info == nil {
		return nil, errors.New("invalid native session")
	}
	info["permission"], _ = json.Marshal(rules)
	a.Info, _ = json.Marshal(info)
	return json.Marshal(a)
}
func Open(ctx context.Context, bin, provider string, m Model, archives Archives) (*Session, error) {
	dir, err := os.MkdirTemp("", "hornhoof-agent-"+provider+"-")
	if err != nil {
		return nil, err
	}
	s := &Session{Bin: bin, Dir: dir, Provider: provider, Password: rand.Text(), archives: archives}
	ok := false
	defer func() {
		if !ok {
			s.Stop()
			os.RemoveAll(dir)
		}
	}()
	if err = os.Mkdir(s.Workspace(), 0700); err != nil {
		return nil, err
	}
	sdk := "@ai-sdk/openai-compatible"
	if m.Protocol == "anthropic" {
		sdk = "@ai-sdk/anthropic"
	}
	config, permission := clientConfig(m, sdk)
	data, err := json.Marshal(config)
	if err != nil {
		return nil, err
	}
	s.env = append(s.ClientEnv(), "OPENCODE_CONFIG_CONTENT="+string(data), "OPENCODE_DISABLE_MODELS_FETCH=1", "OPENCODE_DISABLE_AUTOUPDATE=1", "OPENCODE_DISABLE_DEFAULT_PLUGINS=1", "OPENCODE_DISABLE_LSP_DOWNLOAD=1")
	previous, err := archives.Read(provider)
	if err == nil {
		var a struct{ Info struct{ ID string } }
		if json.Unmarshal(previous, &a) != nil || !strings.HasPrefix(a.Info.ID, "ses_") {
			return nil, errors.New("invalid saved session")
		}
		previous, err = restorePermissions(previous, permission)
		if err != nil {
			return nil, err
		}
		file := filepath.Join(dir, "restore.json")
		if err = os.WriteFile(file, previous, 0600); err != nil {
			return nil, err
		}
		if err = s.command(ctx, "import", file).Run(); err != nil {
			return nil, errors.New("OpenCode could not restore its session")
		}
		os.Remove(file)
		s.ID = a.Info.ID
	} else if !errors.Is(err, fs.ErrNotExist) {
		return nil, err
	}
	if err = s.start(ctx); err != nil {
		return nil, err
	}
	if s.ID == "" {
		var info struct{ ID string }
		if err = s.call(ctx, "POST", "/session", map[string]any{"title": m.Agent, "permission": permission}, &info); err != nil {
			return nil, err
		}
		s.ID = info.ID
	}
	if !strings.HasPrefix(s.ID, "ses_") {
		return nil, errors.New("OpenCode did not return a session")
	}
	if err = s.save(ctx); err != nil {
		return nil, err
	}
	ok = true
	go s.watch()
	return s, nil
}
func (s *Session) Prompt(ctx context.Context, id, text string) error {
	data := map[string]any{"messageID": id, "parts": []map[string]string{{"type": "text", "text": text}}}
	var msg Message
	err := s.call(ctx, "POST", "/session/"+s.ID+"/message", data, &msg)
	if err != nil {
		return err
	}
	if saveErr := s.save(ctx); saveErr != nil {
		return saveErr
	}
	if msg.Failed() {
		return errors.New("the connected model could not complete the message")
	}
	return nil
}
func (s *Session) save(ctx context.Context) error {
	s.snapshot.Lock()
	defer s.snapshot.Unlock()
	if s.Exited() {
		return errors.New("OpenCode has exited")
	}
	var a archive
	if err := s.call(ctx, "GET", "/session/"+s.ID, nil, &a.Info); err != nil {
		return err
	}
	if err := s.call(ctx, "GET", "/session/"+s.ID+"/message", nil, &a.Messages); err != nil {
		return err
	}
	data, err := json.Marshal(a)
	if err != nil {
		return err
	}
	sum := sha256.Sum256(data)
	if sum == s.lastSaved {
		return nil
	}
	if err = s.archives.Write(s.Provider, data); err != nil {
		return err
	}
	s.lastSaved = sum
	return nil
}

func (s *Session) watch() {
	for !s.Exited() {
		s.watchStream()
		select {
		case <-s.ended:
			return
		case <-time.After(time.Second):
		}
	}
}

func (s *Session) watchStream() {
	req, _ := http.NewRequest("GET", s.URL+"/event", nil)
	req.SetBasicAuth("opencode", s.Password)
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return
	}
	defer res.Body.Close()
	// Reconcile once after attaching: an idle event can have occurred while the stream was down.
	if res.StatusCode != http.StatusOK || !s.checkpoint() {
		return
	}
	scan := bufio.NewScanner(res.Body)
	scan.Buffer(make([]byte, 4096), 2<<20)
	for scan.Scan() {
		line, ok := strings.CutPrefix(scan.Text(), "data: ")
		if !ok {
			continue
		}
		var ev struct {
			Type       string
			Properties struct{ SessionID string }
		}
		if json.Unmarshal([]byte(line), &ev) == nil && ev.Type == "session.idle" && ev.Properties.SessionID == s.ID {
			if !s.checkpoint() {
				return
			}
		}
	}
}

func (s *Session) checkpoint() bool {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.save(ctx) == nil
}
