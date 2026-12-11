package main

import (
	"crypto/hmac"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

// This boot's proof is visible only to the local Docker owner via docker exec.
const planProofFile = "/dev/shm/hornhoof-plan-proof"

func planRoutes(mux *http.ServeMux, store projectStore, proof string, models *agentModels) {
	type attempt struct {
		Stage string `json:"stage"`
		At    int64  `json:"at"`
	}
	var writes sync.Mutex
	var attempts sync.Map
	record := func(id, stage string) { attempts.Store(id, attempt{stage, time.Now().UnixMilli()}) }
	browserKeys := deviceRoutes(mux, store, record)
	modelRoutes(mux, store, browserKeys, record, models, &writes)
	consoleRoutes(mux, store, proof)
	mux.HandleFunc("/api/plans", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		if !localRequest(r) {
			http.Error(w, "Forbidden", 403)
			return
		}
		if r.Method != "GET" {
			w.Header().Set("Allow", "GET")
			http.Error(w, "Method not allowed", 405)
			return
		}
		connected, pending := []string{}, []string{}
		limits := map[string]plan.UsageLimit{}
		activity := map[string]attempt{}
		for _, p := range plan.Providers {
			if v, ok := attempts.Load(p.ID); ok {
				a := v.(attempt)
				if a.Stage == "connecting" && time.Since(time.UnixMilli(a.At)) > 30*time.Minute {
					a.Stage = "failed"
				}
				activity[p.ID] = a
			}
			header, err := store.ReadPrefix(plan.ProfileFile(p.ID), plan.HeaderSize)
			if errors.Is(err, fs.ErrNotExist) {
				continue
			}
			if err != nil || len(header) == 0 {
				http.Error(w, "Could not read subscriptions", 500)
				return
			}
			switch header[0] {
			case plan.LimitedEnvelope:
				l, e := plan.ReadLimit(header)
				if e != nil {
					http.Error(w, "Invalid saved limit", 500)
					return
				}
				limits[p.ID] = l
				connected = append(connected, p.ID)
			case plan.PendingEnvelope:
				pending = append(pending, p.ID)
			case plan.BrowserEnvelope, plan.EnvelopeVersion:
				connected = append(connected, p.ID)
			default:
				http.Error(w, "Invalid saved profile", 500)
				return
			}
		}
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(struct {
			Limits      map[string]plan.UsageLimit `json:"limits,omitempty"`
			Pending     []string                   `json:"pending"`
			Browser     bool                       `json:"browserLogin"`
			Activity    map[string]attempt         `json:"activity"`
			Providers   []plan.Provider            `json:"providers"`
			Connected   []string                   `json:"connected"`
			Instance    string                     `json:"instance"`
			AgentModels bool                       `json:"agentModels"`
			HostOS      string                     `json:"hostOS,omitempty"`
		}{limits, pending, len(browserKeys["codex"]) == 32, activity, plan.Providers, connected, plan.Instance(proof), true, os.Getenv("HORNHOOF_MANAGER_OS")})
	})
	mux.HandleFunc("/api/plan-profile/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		id := strings.TrimPrefix(r.URL.Path, "/api/plan-profile/")
		if !localRequest(r) || r.Header.Get("Origin") != "" || !plan.Valid(id) || !hmac.Equal([]byte(r.Header.Get("Authorization")), []byte("Bearer "+plan.Grant(proof, id))) {
			http.Error(w, "Forbidden", 403)
			return
		}
		file := plan.ProfileFile(id)
		switch r.Method {
		case "PATCH":
			writes.Lock()
			defer writes.Unlock()
			w.WriteHeader(models.unlock(store, id, r))
		case "GET":
			data, err := store.ReadFile(file)
			if errors.Is(err, fs.ErrNotExist) {
				w.WriteHeader(404)
				return
			}
			if err != nil {
				http.Error(w, "Could not read profile", 500)
				return
			}
			w.Header().Set("Content-Type", "application/octet-stream")
			w.Write(data)
		case "POST":
			b, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 16))
			stage := string(b)
			if err != nil || (stage != "connecting" && stage != "failed") {
				http.Error(w, "Invalid progress", 400)
				return
			}
			record(id, stage)
			w.WriteHeader(204)
		case "PUT":
			body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, plan.MaxProfile))
			if err != nil {
				http.Error(w, "Profile exceeds limit", 413)
				return
			}
			if len(body) <= plan.EnvelopeSize || (body[0] != plan.EnvelopeVersion && body[0] != plan.BrowserEnvelope && body[0] != plan.PendingEnvelope && body[0] != plan.LimitedEnvelope) {
				http.Error(w, "Invalid sealed profile", 400)
				return
			}
			if body[0] == plan.LimitedEnvelope {
				if _, e := plan.ReadLimit(body); e != nil || len(body) < plan.HeaderSize+49 {
					http.Error(w, "Invalid limit record", 400)
					return
				}
			}
			writes.Lock()
			defer writes.Unlock()
			if body[0] == plan.PendingEnvelope {
				exists, e := store.Exists(file)
				if e != nil {
					http.Error(w, "Could not read profile", 500)
					return
				}
				if exists {
					w.WriteHeader(204)
					return
				}
			}
			if err = store.WriteFile(file, body); err != nil {
				http.Error(w, "Could not store profile", 500)
				return
			}
			models.forget(id)
			if body[0] != plan.PendingEnvelope {
				record(id, "saved")
			}
			w.WriteHeader(204)
		default:
			w.Header().Set("Allow", "GET, POST, PUT")
			http.Error(w, "Method not allowed", 405)
		}
	})
}
