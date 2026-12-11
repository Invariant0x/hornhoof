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

type attempt struct {
	Stage string `json:"stage"`
	At    int64  `json:"at"`
}

type planProfiles struct {
	store        projectStore
	proof        string
	models       *agentModels
	browserLogin bool
	writes       sync.Mutex
	attempts     sync.Map
}

func planRoutes(mux *http.ServeMux, store projectStore, proof string, models *agentModels) {
	p := &planProfiles{store: store, proof: proof, models: models}
	keys := deviceRoutes(mux, store, p.record)
	p.browserLogin = len(keys["codex"]) == 32
	modelRoutes(mux, store, keys, p.record, models, &p.writes)
	consoleRoutes(mux, store, proof)
	mux.HandleFunc("/api/plans", p.list)
	mux.HandleFunc("/api/plan-profile/", p.profile)
}

func (p *planProfiles) record(id, stage string) {
	p.attempts.Store(id, attempt{stage, time.Now().UnixMilli()})
}

func (p *planProfiles) list(w http.ResponseWriter, r *http.Request) {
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
	for _, provider := range plan.Providers {
		if v, ok := p.attempts.Load(provider.ID); ok {
			a := v.(attempt)
			if a.Stage == "connecting" && time.Since(time.UnixMilli(a.At)) > 30*time.Minute {
				a.Stage = "failed"
			}
			activity[provider.ID] = a
		}
		header, err := p.store.ReadPrefix(plan.ProfileFile(provider.ID), plan.HeaderSize)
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
			limits[provider.ID] = l
			connected = append(connected, provider.ID)
		case plan.PendingEnvelope:
			pending = append(pending, provider.ID)
		case plan.BrowserEnvelope, plan.EnvelopeVersion:
			connected = append(connected, provider.ID)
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
	}{limits, pending, p.browserLogin, activity, plan.Providers, connected, plan.Instance(p.proof), true, os.Getenv("HORNHOOF_MANAGER_OS")})
}

func machineGrant(r *http.Request, proof, id string) bool {
	return localRequest(r) && r.Header.Get("Origin") == "" && plan.Valid(id) && hmac.Equal([]byte(r.Header.Get("Authorization")), []byte("Bearer "+plan.Grant(proof, id)))
}
func (p *planProfiles) profile(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	id := strings.TrimPrefix(r.URL.Path, "/api/plan-profile/")
	if !machineGrant(r, p.proof, id) {
		http.Error(w, "Forbidden", 403)
		return
	}
	file := plan.ProfileFile(id)
	switch r.Method {
	case "PATCH":
		p.writes.Lock()
		defer p.writes.Unlock()
		w.WriteHeader(p.models.unlock(p.store, id, r))
	case "GET":
		data, err := p.store.ReadFile(file)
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
		p.record(id, stage)
		w.WriteHeader(204)
	case "PUT":
		p.save(w, r, id)
	default:
		w.Header().Set("Allow", "GET, POST, PUT, PATCH")
		http.Error(w, "Method not allowed", 405)
	}
}

func (p *planProfiles) save(w http.ResponseWriter, r *http.Request, id string) {
	file := plan.ProfileFile(id)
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
	p.writes.Lock()
	defer p.writes.Unlock()
	if body[0] == plan.PendingEnvelope {
		exists, e := p.store.Exists(file)
		if e != nil {
			http.Error(w, "Could not read profile", 500)
			return
		}
		if exists {
			w.WriteHeader(204)
			return
		}
	}
	if err = p.store.WriteFile(file, body); err != nil {
		http.Error(w, "Could not store profile", 500)
		return
	}
	p.models.forget(id)
	if body[0] != plan.PendingEnvelope {
		p.record(id, "saved")
	}
	w.WriteHeader(204)
}
