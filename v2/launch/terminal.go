package main

import (
	"bufio"
	"context"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
	"github.com/creack/pty"
	"github.com/gorilla/websocket"
)

func terminalSize(cols, rows int) *pty.Winsize {
	return &pty.Winsize{Cols: uint16(min(max(cols, 2), 500)), Rows: uint16(min(max(rows, 2), 200))}
}
func muxCommand(ctx context.Context, s *opencode.Session, args ...string) *exec.Cmd {
	return openCodeHost(s).command(ctx, args...)
}
func (s *agentSessions) attach(ctx context.Context, session *opencode.Session, size *pty.Winsize) (*exec.Cmd, *os.File, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	host := openCodeHost(session)
	if host.command(ctx, "has-session", "-t", "orchestrator").Run() != nil {
		if err := host.start(ctx, size, []string{session.Bin, "attach", session.URL, "--session", session.ID}); err != nil {
			return nil, nil, err
		}
	}
	return host.attach(ctx, size)
}
func (room *agentRoom) terminal(w http.ResponseWriter, r *http.Request) {
	if room.company(w, r) == nil {
		return
	}
	if r.Header.Get("Origin") != "http://"+r.Host {
		http.Error(w, "Forbidden", 403)
		return
	}
	q, err := url.ParseQuery(r.URL.RawQuery)
	if err != nil {
		http.Error(w, "Bad Request", 400)
		return
	}
	provider := q.Get("provider")
	changed, release, allowed := room.watchConnection(provider)
	if !allowed {
		http.Error(w, "Conflict", 409)
		return
	}
	defer release()
	upgrader := websocket.Upgrader{}
	ws, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer ws.Close()
	refuse := func() {
		ws.WriteControl(websocket.CloseMessage, websocket.FormatCloseMessage(4404, "no_terminal"), time.Now().Add(time.Second))
	}
	entry, ok := room.models.terminalActivation(provider, q)
	if !ok {
		refuse()
		return
	}
	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	go func() {
		select {
		case <-ctx.Done():
		case <-changed:
			cancel()
			ws.Close()
		}
	}()
	preparing, stop := context.WithTimeout(ctx, 3*time.Minute)
	session, err := room.sessions.openBound(preparing, provider, entry.connection.revision)
	stop()
	if err != nil {
		refuse()
		return
	}
	stillActive := func() bool {
		select {
		case <-changed:
			return false
		default:
		}
		select {
		case <-ctx.Done():
			return false
		default:
		}
		current, ok := room.models.activation(provider)
		if !ok || current.version != entry.version {
			return false
		}
		return true
	}
	if !stillActive() {
		refuse()
		return
	}
	cols, _ := strconv.Atoi(q.Get("cols"))
	rows, _ := strconv.Atoi(q.Get("rows"))
	cmd, tty, err := room.sessions.attach(ctx, session, terminalSize(cols, rows))
	if err != nil {
		refuse()
		return
	}
	// streamTerminal reaps only the viewer.
	streamTerminal(ctx, ws, cmd, tty, stillActive)
}

func (a *agentModels) terminalActivation(id string, q url.Values) (activeEntry, bool) {
	e, ok := a.activation(id)
	if !ok {
		return activeEntry{}, false
	}
	vals, present := q["activation"]
	if present && (len(vals) != 1 || vals[0] == "" || vals[0] != e.version) {
		return activeEntry{}, false
	}
	return e, true
}

func streamTerminal(ctx context.Context, ws *websocket.Conn, cmd *exec.Cmd, tty *os.File, allowed func() bool) {
	done := make(chan struct{})
	started := false
	defer func() {
		ws.Close()
		cmd.Process.Kill()
		tty.Close()
		cmd.Wait()
		if started {
			<-done
		}
	}()
	stop := context.AfterFunc(ctx, func() { ws.Close() })
	defer stop()
	ws.SetReadLimit(65536)
	ws.SetWriteDeadline(time.Now().Add(8 * time.Second))
	if ctx.Err() != nil || allowed == nil || !allowed() {
		return
	}
	if ws.WriteJSON(map[string]any{"type": "ready", "write": true, "message": false}) != nil {
		return
	}
	started = true
	go func() {
		defer close(done)
		defer ws.Close()
		reader := bufio.NewReaderSize(tty, 8192)
		for {
			var b strings.Builder
			for b.Len() == 0 || reader.Buffered() > 0 {
				ch, _, e := reader.ReadRune()
				if e != nil {
					return
				}
				b.WriteRune(ch)
			}
			if ctx.Err() != nil || !allowed() {
				return
			}
			ws.SetWriteDeadline(time.Now().Add(8 * time.Second))
			if ws.WriteJSON(map[string]string{"type": "data", "data": b.String()}) != nil {
				return
			}
		}
	}()
	for {
		if ctx.Err() != nil || !allowed() {
			return
		}
		var frame struct {
			Type, Data string
			Cols, Rows int
		}
		if ws.ReadJSON(&frame) != nil {
			return
		}
		if ctx.Err() != nil || !allowed() {
			return
		}
		switch frame.Type {
		case "resize":
			if pty.Setsize(tty, terminalSize(frame.Cols, frame.Rows)) != nil {
				return
			}
		case "input":
			if n, err := io.WriteString(tty, frame.Data); err != nil || n != len(frame.Data) {
				return
			}
		default:
			return
		}
	}
}
