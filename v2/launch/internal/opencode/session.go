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

type Disk interface {
	ReadFile(string) ([]byte, error)
	WriteFile(string, []byte) error
}
type Model struct{ ID, Protocol, URL, Key string }
type Message struct {
	Info struct {
		ID, Role string
		ParentID string `json:"parentID"`
		Error    json.RawMessage
		Time     struct{ Created, Completed int64 }
	}
	Parts []struct {
		Type, Text         string
		Synthetic, Ignored bool
	}
}

func (m Message) Failed() bool { return len(m.Info.Error) > 0 && string(m.Info.Error) != "null" }

type Archive struct {
	Info     json.RawMessage `json:"info"`
	Messages json.RawMessage `json:"messages"`
}
type Session struct {
	ID, URL, Password, Bin, Dir, Provider string
	env                                   []string
	disk                                  Disk
	ended                                 chan struct{}
	process                               *os.Process
	lastSaved                             [32]byte
	snapshot                              sync.Mutex
}

func Filename(provider string) string { return "session-" + provider + ".json" }
func (s *Session) Command(ctx context.Context, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, s.Bin, args...)
	cmd.Dir = s.Dir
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
	cmd := s.Command(context.Background(), "serve", "--hostname", "127.0.0.1", "--port", strconv.Itoa(port))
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
func Open(ctx context.Context, bin, provider string, m Model, disk Disk) (*Session, error) {
	dir, err := os.MkdirTemp("", "hornhoof-agent-"+provider+"-")
	if err != nil {
		return nil, err
	}
	s := &Session{Bin: bin, Dir: dir, Provider: provider, Password: rand.Text(), disk: disk}
	ok := false
	defer func() {
		if !ok {
			s.Stop()
			os.RemoveAll(dir)
		}
	}()
	sdk := "@ai-sdk/openai-compatible"
	if m.Protocol == "anthropic" {
		sdk = "@ai-sdk/anthropic"
	}
	config := map[string]any{"model": "project/" + m.ID, "small_model": "project/" + m.ID, "enabled_providers": []string{"project"}, "default_agent": "orchestrator",
		"agent":      map[string]any{"orchestrator": map[string]any{"mode": "primary", "prompt": "You are the company orchestrator. Help the owner define their aim and plan work. Reply in their language.", "tools": map[string]bool{"*": false}, "permission": map[string]string{"*": "deny"}}},
		"provider":   map[string]any{"project": map[string]any{"npm": sdk, "name": "Project", "options": map[string]string{"baseURL": m.URL, "apiKey": m.Key}, "models": map[string]any{m.ID: map[string]any{"name": m.ID}}}},
		"permission": map[string]string{"*": "deny"}, "share": "disabled", "autoupdate": false}
	data, err := json.Marshal(config)
	if err != nil {
		return nil, err
	}
	s.env = []string{"HOME=" + dir, "TMPDIR=" + dir, "PATH=/usr/bin:/bin", "TERM=xterm-256color", "COLORTERM=truecolor", "LANG=C.UTF-8", "OPENCODE_SERVER_PASSWORD=" + s.Password, "OPENCODE_CONFIG_CONTENT=" + string(data), "OPENCODE_DISABLE_MODELS_FETCH=1", "OPENCODE_DISABLE_AUTOUPDATE=1", "OPENCODE_DISABLE_DEFAULT_PLUGINS=1", "OPENCODE_DISABLE_LSP_DOWNLOAD=1"}
	previous, err := disk.ReadFile(Filename(provider))
	if err == nil {
		var a struct{ Info struct{ ID string } }
		if json.Unmarshal(previous, &a) != nil || !strings.HasPrefix(a.Info.ID, "ses_") {
			return nil, errors.New("invalid saved session")
		}
		file := filepath.Join(dir, "restore.json")
		if err = os.WriteFile(file, previous, 0600); err != nil {
			return nil, err
		}
		if err = s.Command(ctx, "import", file).Run(); err != nil {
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
		if err = s.call(ctx, "POST", "/session", map[string]any{"title": "Orchestrator", "permission": []map[string]string{{"permission": "*", "pattern": "*", "action": "deny"}}}, &info); err != nil {
			return nil, err
		}
		s.ID = info.ID
	}
	if !strings.HasPrefix(s.ID, "ses_") {
		return nil, errors.New("OpenCode did not return a session")
	}
	if err = s.Save(ctx); err != nil {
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
	if saveErr := s.Save(ctx); saveErr != nil {
		return saveErr
	}
	if msg.Failed() {
		return errors.New("the connected model could not complete the message")
	}
	return nil
}
func (s *Session) Save(ctx context.Context) error {
	s.snapshot.Lock()
	defer s.snapshot.Unlock()
	var a Archive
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
	if err = s.disk.WriteFile(Filename(s.Provider), data); err != nil {
		return err
	}
	s.lastSaved = sum
	return nil
}

func (s *Session) watch() {
	for {
		req, _ := http.NewRequest("GET", s.URL+"/event", nil)
		req.SetBasicAuth("opencode", s.Password)
		res, err := http.DefaultClient.Do(req)
		if err == nil {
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
					ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
					s.Save(ctx)
					cancel()
				}
			}
			res.Body.Close()
		}
		select {
		case <-s.ended:
			return
		case <-time.After(time.Second):
		}
	}
}
