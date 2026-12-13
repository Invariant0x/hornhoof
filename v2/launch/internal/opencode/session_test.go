package opencode

import (
	"context"
	"errors"
	"io"
	"io/fs"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"
)

func TestHealthReadHasNoJSONBodyAndAuthenticates(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		user, password, ok := r.BasicAuth()
		if !ok || user != "opencode" || password != "fixture" {
			t.Error("missing runtime authentication")
		}
		if r.Header.Get("Content-Type") != "" {
			t.Error("a health request must not announce a JSON request body")
		}
		w.Write([]byte(`{"healthy":true}`))
	}))
	defer server.Close()
	s := Session{URL: server.URL, Password: "fixture"}
	var health struct{ Healthy bool }
	if err := s.call(context.Background(), "GET", "/global/health", nil, &health); err != nil || !health.Healthy {
		t.Fatal("health read failed", err)
	}
}

type retryArchive struct {
	attempts atomic.Int32
	saved    chan struct{}
}

func (*retryArchive) Read(string) ([]byte, error) { return nil, fs.ErrNotExist }
func (a *retryArchive) Write(_ string, _ []byte) error {
	if a.attempts.Add(1) == 1 {
		return errors.New("temporary write failure")
	}
	select {
	case a.saved <- struct{}{}:
	default:
	}
	return nil
}
func TestTerminalCheckpointRecoversWithoutAnotherModelTurn(t *testing.T) {
	ended := make(chan struct{})
	archive := &retryArchive{saved: make(chan struct{}, 1)}
	var streams atomic.Int32
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/event":
			w.Header().Set("Content-Type", "text/event-stream")
			if streams.Add(1) == 1 {
				io.WriteString(w, "data: {\"type\":\"session.idle\",\"properties\":{\"sessionID\":\"ses_one\"}}\n\n")
			} else {
				w.WriteHeader(200)
			}
			w.(http.Flusher).Flush()
			select {
			case <-r.Context().Done():
			case <-ended:
			}
		case "/session/ses_one":
			io.WriteString(w, `{"id":"ses_one"}`)
		case "/session/ses_one/message":
			io.WriteString(w, "[]")
		default:
			http.NotFound(w, r)
		}
	}))
	defer server.Close()
	defer close(ended)
	sess := Session{ID: "ses_one", URL: server.URL, Provider: "local_model", archives: archive, ended: ended}
	go sess.watch()
	select {
	case <-archive.saved:
	case <-time.After(4 * time.Second):
		t.Fatal("checkpoint was lost after a temporary disk failure")
	}
}

func TestSessionWorkspace(t *testing.T) {
	s := Session{Dir: t.TempDir(), Bin: "unused"}
	cmd := s.command(context.Background(), "serve")
	if cmd.Dir == s.Dir {
		t.Fatal("workspace must differ from session Dir")
	}
	if cmd.Dir != s.Workspace() {
		t.Fatal("cmd.Dir must equal Workspace()")
	}
}

func TestSessionLocalEnvironment(t *testing.T) {
	s := Session{Dir: t.TempDir(), Password: "sample"}
	env := s.ClientEnv()
	foundOffline := false
	foundPassword := false
	for _, kv := range env {
		if kv == "npm_config_offline=true" {
			foundOffline = true
		}
		if kv == "OPENCODE_SERVER_PASSWORD=sample" {
			foundPassword = true
		}
	}
	if !foundOffline {
		t.Fatal("ClientEnv must contain npm_config_offline=true")
	}
	if !foundPassword {
		t.Fatal("ClientEnv must contain OPENCODE_SERVER_PASSWORD=sample")
	}
	t.Setenv("HORNHOOF_TEST_INHERIT", "should_not_appear")
	env2 := s.ClientEnv()
	for _, kv := range env2 {
		if kv == "HORNHOOF_TEST_INHERIT=should_not_appear" {
			t.Fatal("test process environment value must not be inherited")
		}
	}
	env[0] = "MUTATED=VALUE"
	env3 := s.ClientEnv()
	for _, kv := range env3 {
		if kv == "MUTATED=VALUE" {
			t.Fatal("mutating one returned slice must not alter the next call")
		}
	}
}
