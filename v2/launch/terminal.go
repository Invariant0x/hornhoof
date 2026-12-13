package main

import (
	"bufio"
	"context"
	"io"
	"net/http"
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
	provider := r.URL.Query().Get("provider")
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
	if !room.models.available(provider) {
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
	session, err := room.sessions.open(preparing, provider)
	stop()
	if err != nil {
		refuse()
		return
	}
	cols, _ := strconv.Atoi(r.URL.Query().Get("cols"))
	rows, _ := strconv.Atoi(r.URL.Query().Get("rows"))
	cmd, tty, err := room.sessions.attach(ctx, session, terminalSize(cols, rows))
	if err != nil {
		refuse()
		return
	}
	defer func() { tty.Close(); cmd.Process.Kill(); cmd.Wait() }()
	ws.SetReadLimit(65536)
	if ws.WriteJSON(map[string]any{"type": "ready", "write": true, "message": false}) != nil {
		return
	}
	go func() {
		defer ws.Close()
		// Chunk at rune boundaries. Terminal control sequences themselves pass through unmodified.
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
			ws.SetWriteDeadline(time.Now().Add(8 * time.Second))
			if ws.WriteJSON(map[string]string{"type": "data", "data": b.String()}) != nil {
				return
			}
		}
	}()
	for {
		var frame struct {
			Type, Data string
			Cols, Rows int
		}
		if ws.ReadJSON(&frame) != nil {
			return
		}
		select {
		case <-changed:
			return
		default:
		}
		switch frame.Type {
		case "resize":
			if pty.Setsize(tty, terminalSize(frame.Cols, frame.Rows)) != nil {
				return
			}
		case "input":
			if _, err := io.WriteString(tty, frame.Data); err != nil {
				return
			}
		default:
			return
		}
	}
}
