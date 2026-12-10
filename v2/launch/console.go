package main

import (
	"bytes"
	"context"
	"crypto/hmac"
	"encoding/json"
	"fmt"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"io"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
	"strings"
	"time"
)

var consoleDir = regexp.MustCompile(`^hornhoof-console-[0-9]+$`)

func consoleRoutes(mux *http.ServeMux, store projectStore, proof string) {
	mux.HandleFunc("/api/console-client/", func(w http.ResponseWriter, r *http.Request) {
		id := strings.TrimPrefix(r.URL.Path, "/api/console-client/")
		if !localRequest(r) || r.Method != "POST" || r.Header.Get("Origin") != "" || !device.ConsoleProvider(id) || !hmac.Equal([]byte(r.Header.Get("Authorization")), []byte("Bearer "+plan.Grant(proof, id))) {
			http.Error(w, "Forbidden", 403)
			return
		}
		base, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 64))
		if err != nil || !consoleDir.Match(base) {
			http.Error(w, "Invalid session", 400)
			return
		}
		dir := filepath.Join(os.TempDir(), string(base))
		info, err := os.Lstat(dir)
		if err != nil || !info.IsDir() || info.Mode().Perm() != 0700 {
			http.Error(w, "Invalid session", 400)
			return
		}
		if err = device.PrepareConsole(r.Context(), store, dir, id); err != nil {
			http.Error(w, "Could not prepare the verified client. Check network and disk space.", 503)
			return
		}
		w.WriteHeader(204)
	})
}
func consoleLogin(id, grant string, restoring bool) error {
	var keys map[string][]byte
	if !device.ConsoleProvider(id) || json.Unmarshal([]byte(os.Getenv("HORNHOOF_PROFILE_PUBLIC_KEYS")), &keys) != nil || len(keys[id]) != 32 {
		return fmt.Errorf("open the connection in the wizard")
	}
	dir, err := os.MkdirTemp("", "hornhoof-console-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(dir)
	session, stop := signal.NotifyContext(context.Background(), os.Interrupt)
	defer stop()
	ctx, cancel := context.WithTimeout(session, 30*time.Minute)
	defer cancel()
	send := func(method, path string, data []byte) error {
		req, err := http.NewRequestWithContext(ctx, method, "http://127.0.0.1:8080/api/"+path+"/"+id, bytes.NewReader(data))
		if err != nil {
			return err
		}
		req.Header.Set("Authorization", "Bearer "+grant)
		res, err := http.DefaultClient.Do(req)
		if err != nil {
			return err
		}
		defer res.Body.Close()
		if res.StatusCode != 204 {
			return fmt.Errorf("project rejected %s (%d)", path, res.StatusCode)
		}
		return nil
	}
	fmt.Println("Preparing the verified provider client in this project...")
	if err = send("POST", "console-client", []byte(filepath.Base(dir))); err != nil {
		return err
	}
	var restored io.Reader
	if restoring {
		restored = os.Stdin
	}
	if err = device.Console(ctx, dir, id, keys[id], restored, func(blob []byte) error { return send("PUT", "plan-profile", blob) }); err != nil {
		return err
	}
	fmt.Println("Connection verified and saved. Return to Hornhoof.")
	return nil
}
