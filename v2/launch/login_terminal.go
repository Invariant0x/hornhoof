package main

import (
	"context"
	"crypto/sha256"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/gorilla/websocket"
)

const (
	loginTerminalTimeout = 10 * time.Minute
	loginTerminalWSWrite = 10 * time.Second
	loginTerminalMaxMsg  = 8192
)

func (p *planProfiles) loginTerminal(keys map[string][]byte) http.HandlerFunc {
	slot := make(chan struct{}, 1)
	return func(w http.ResponseWriter, r *http.Request) {
		id := strings.TrimPrefix(r.URL.Path, "/api/login-terminal/")
		if r.Method != http.MethodGet || r.URL.RawQuery != "" ||
			!localRequest(r) || r.Header.Get("Origin") != "http://"+r.Host ||
			plan.LoginMethod(id) != plan.ConsoleLogin ||
			len(keys[plan.ProviderID(id)]) != 32 {
			http.Error(w, "Forbidden", 403)
			return
		}
		if !registeredConnection(w, r, p.models.catalog, id) {
			return
		}
		select {
		case slot <- struct{}{}:
		default:
			http.Error(w, "Conflict", 409)
			return
		}
		defer func() { <-slot }()
		upgrader := websocket.Upgrader{HandshakeTimeout: loginTerminalWSWrite}
		conn, err := upgrader.Upgrade(w, r, nil)
		if err != nil {
			return
		}
		defer conn.Close()
		conn.SetReadLimit(loginTerminalMaxMsg)
		ctx, cancel := context.WithTimeout(r.Context(), loginTerminalTimeout)
		defer cancel()
		p.loginSession(ctx, cancel, conn, id, keys)
	}
}

func (p *planProfiles) loginSession(ctx context.Context, cancel context.CancelFunc, conn *websocket.Conn, id string, keys map[string][]byte) {
	p.models.beginLogin(id)
	defer func() {
		if current, ok := p.models.activity(id); ok && current.Stage == "connecting" {
			p.models.attempts.Delete(id)
		}
	}()

	tmpDir, err := os.MkdirTemp("", "hornhoof-login")
	if err != nil {
		writeLoginMsg(conn, "failed")
		return
	}
	defer os.RemoveAll(tmpDir)

	pr, pw, err := os.Pipe()
	if err != nil {
		writeLoginMsg(conn, "failed")
		return
	}
	defer pr.Close()
	defer pw.Close()

	go func() {
		defer cancel()
		defer pw.Close()
		for {
			_ = conn.SetReadDeadline(time.Now().Add(loginTerminalTimeout))
			var msg struct {
				Type string `json:"type"`
				Data string `json:"data"`
			}
			if err := conn.ReadJSON(&msg); err != nil || msg.Type != "input" {
				return
			}
			msg.Data = strings.ReplaceAll(msg.Data, "\r", "\n")
			if _, err := pw.WriteString(msg.Data); err != nil {
				return
			}
		}
	}()

	if err := device.PrepareConsole(ctx, p.store, tmpDir, id); err != nil {
		writeLoginMsg(conn, "failed")
		return
	}

	writeLoginMsg(conn, "ready")

	var digest string
	save := func(blob []byte) error {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if p.saveProfile(id, blob) != 204 {
			return io.ErrClosedPipe
		}
		digest = fmt.Sprintf("%x", sha256.Sum256(blob))
		return nil
	}

	out := &loginWriter{conn: conn}

	if err := device.ConsoleSession(ctx, tmpDir, id, keys[plan.ProviderID(id)], nil, save, pr, out); err != nil {
		writeLoginMsg(conn, "failed")
		return
	}

	if digest != "" && ctx.Err() == nil {
		snapshot, archive, err := device.SessionRates(ctx, tmpDir, plan.ProviderID(id))
		if err == nil {
			defer clear(archive)
			if len(snapshot.Windows) > 0 && ctx.Err() == nil {
				p.publishRates(id, digest, snapshot, archive)
			}
		}
	}

	writeLoginMsg(conn, "saved")
}

func writeLoginMsg(conn *websocket.Conn, msg string) {
	_ = conn.SetWriteDeadline(time.Now().Add(loginTerminalWSWrite))
	_ = conn.WriteJSON(map[string]string{"type": msg})
}

type loginWriter struct {
	conn *websocket.Conn
}

func (lw *loginWriter) Write(p []byte) (int, error) {
	_ = lw.conn.SetWriteDeadline(time.Now().Add(loginTerminalWSWrite))
	err := lw.conn.WriteJSON(map[string]string{"type": "data", "data": string(p)})
	if err != nil {
		return 0, err
	}
	return len(p), nil
}
