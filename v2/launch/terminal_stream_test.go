package main

import (
	"context"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"os/exec"
	"runtime"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/gorilla/websocket"
)

func TestTerminalStreamStops(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("no /bin/sleep on windows")
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	var allow atomic.Bool
	allow.Store(true)
	end := make(chan bool, 1)
	pipe := make(chan *os.File, 1)
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		s, e := (&websocket.Upgrader{}).Upgrade(w, r, nil)
		if e != nil {
			t.Error("upgrade")
			return
		}
		defer s.Close()
		cmd := exec.CommandContext(ctx, "/bin/sleep", "6")
		if e := cmd.Start(); e != nil {
			t.Error(e)
			return
		}
		tty, out, e := os.Pipe()
		if e != nil {
			t.Error(e)
			return
		}
		defer out.Close()
		pipe <- out
		streamTerminal(ctx, s, cmd, tty, allow.Load)
		end <- cmd.ProcessState != nil
	}))
	defer server.Close()
	c, _, e := websocket.DefaultDialer.Dial("ws"+strings.TrimPrefix(server.URL, "http"), nil)
	if e != nil {
		t.Fatal(e)
	}
	defer c.Close()
	c.SetReadDeadline(time.Now().Add(2 * time.Second))
	var status struct {
		Type string
	}
	if e := c.ReadJSON(&status); e != nil || status.Type != "ready" {
		t.Fatal("not ready")
	}
	allow.Store(false)
	(<-pipe).Write([]byte("private"))
	c.SetReadDeadline(time.Now().Add(2 * time.Second))
	if c.ReadJSON(&status) == nil {
		t.Fatal("output after revoke")
	}
	select {
	case reaped := <-end:
		if !reaped {
			t.Fatal("not reaped")
		}
	case <-time.After(2 * time.Second):
		t.Fatal("viewer did not exit")
	}
}

func TestTerminalActivationChanged(t *testing.T) {
	_, app := trackerProject(t)
	m := app.team.models
	id := "local_model"
	m.set(id, modelConnection{Model: "demo", Key: "first"})
	q := url.Values{"activation": {m.endpointChoices()[id].Version}}
	if _, ok := m.terminalActivation(id, q); !ok {
		t.Fatal("initial activation failed")
	}
	m.set(id, modelConnection{Model: "demo", Key: "second"})
	if _, ok := m.terminalActivation(id, q); ok {
		t.Fatal("stale activation accepted after key change")
	}
	current := m.endpointChoices()[id].Version
	q = url.Values{"activation": {current}}
	q.Add("activation", current)
	if _, ok := m.terminalActivation(id, q); ok {
		t.Fatal("repeated version accepted")
	}
}
