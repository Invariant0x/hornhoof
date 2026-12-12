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
}

func planRoutes(mux *http.ServeMux, store projectStore, proof string, models *agentModels) {
	p := &planProfiles{store: store, proof: proof, models: models}
	catalog, _ := plan.OpenCatalog(store)
	models.catalog = catalog
	keys := deviceRoutes(mux, store, models)
	p.browserLogin = len(keys["codex"]) == 32
	modelRoutes(mux, store, keys, models)
	consoleRoutes(mux, store, proof, catalog)
	mux.HandleFunc("/api/plans", p.list)
	mux.HandleFunc("/api/plan-profile/", p.profile)
	mux.HandleFunc("/api/connections", p.connections)
}

func (m *agentModels) beginLogin(id string) {
	m.writes.Lock()
	m.record(id, "connecting")
	m.writes.Unlock()
}

func (m *agentModels) record(id, stage string) {
	m.attempts.Store(id, attempt{stage, time.Now().UnixMilli()})
}

func (m *agentModels) activity(id string) (attempt, bool) {
	v, ok := m.attempts.Load(id)
	if !ok {
		return attempt{}, false
	}
	a := v.(attempt)
	if a.Stage == "connecting" && time.Since(time.UnixMilli(a.At)) > 30*time.Minute {
		a.Stage = "failed"
	}
	return a, true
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
	if p.models.catalog == nil {
		http.Error(w, "Internal error", 500)
		return
	}
	connected, pending := []string{}, []string{}
	ready, unreadable := []string{}, []string{}
	limits := map[string]plan.UsageLimit{}
	activity := map[string]attempt{}
	providers := p.models.allProviders()
	for _, provider := range providers {
		if a, ok := p.models.activity(provider.ID); ok {
			activity[provider.ID] = a
		}
		header, err := p.store.ReadPrefix(plan.ProfileFile(provider.ID), int64(plan.ProfilePrefixSize))
		if errors.Is(err, fs.ErrNotExist) {
			continue
		}
		if err != nil {
			http.Error(w, "Could not read subscriptions", 500)
			return
		}
		limit, valid := plan.InspectProfile(header)
		switch {
		case !valid:
			unreadable = append(unreadable, provider.ID)
		case header[0] == plan.PendingEnvelope:
			pending = append(pending, provider.ID)
		default:
			connected = append(connected, provider.ID)
			if header[0] == plan.LimitedEnvelope {
				limits[provider.ID] = limit
			} else if p.models.available(provider.ID) {
				ready = append(ready, provider.ID)
			}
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
		Ready       []string                   `json:"ready"`
		Unreadable  []string                   `json:"unreadable"`
		Instance    string                     `json:"instance"`
		AgentModels bool                       `json:"agentModels"`
		HostOS      string                     `json:"hostOS,omitempty"`
	}{limits, pending, p.browserLogin, activity, providers, connected, ready, unreadable, plan.Instance(p.proof), true, os.Getenv("HORNHOOF_MANAGER_OS")})
}

func machineGrant(r *http.Request, proof, id string) bool {
	return localRequest(r) && r.Header.Get("Origin") == "" && plan.Valid(id) && hmac.Equal([]byte(r.Header.Get("Authorization")), []byte("Bearer "+plan.Grant(proof, id)))
}

func registeredConnection(w http.ResponseWriter, r *http.Request, catalog *plan.Catalog, id string) bool {
	if catalog == nil {
		http.Error(w, "Internal error", 500)
		return false
	}
	if _, ok := catalog.Lookup(id); !ok {
		http.NotFound(w, r)
		return false
	}
	return true
}
func (p *planProfiles) profile(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	id := strings.TrimPrefix(r.URL.Path, "/api/plan-profile/")
	if !machineGrant(r, p.proof, id) {
		http.Error(w, "Forbidden", 403)
		return
	}
	if !registeredConnection(w, r, p.models.catalog, id) {
		return
	}
	file := plan.ProfileFile(id)
	switch r.Method {
	case "PATCH":
		p.models.writes.Lock()
		defer p.models.writes.Unlock()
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
		p.models.writes.Lock()
		p.models.record(id, stage)
		p.models.writes.Unlock()
		w.WriteHeader(204)
	case "PUT":
		p.save(w, r, id)
	default:
		w.Header().Set("Allow", "GET, POST, PUT, PATCH")
		http.Error(w, "Method not allowed", 405)
	}
}

func (p *planProfiles) connections(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	if !localRequest(r) || r.Header.Get("Origin") != "http://"+r.Host {
		http.Error(w, "Forbidden", 403)
		return
	}
	if r.Method != "POST" {
		w.Header().Set("Allow", "POST")
		http.Error(w, "Method not allowed", 405)
		return
	}
	if p.models.catalog == nil {
		http.Error(w, "Internal error", 500)
		return
	}
	var body struct {
		Provider string
		Name     string
	}
	if !decode(w, r, &body) {
		return
	}
	added, err := p.models.catalog.Add(body.Provider, body.Name)
	if err != nil {
		switch {
		case errors.Is(err, plan.ErrInvalidConnection):
			http.Error(w, "Invalid connection", 400)
		case errors.Is(err, plan.ErrDuplicateName):
			http.Error(w, "Duplicate name", 409)
		default:
			http.Error(w, "Storage error", 507)
		}
		return
	}
	result(w, 201, added)
}

func (p *planProfiles) save(w http.ResponseWriter, r *http.Request, id string) {
	file := plan.ProfileFile(id)
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, plan.MaxProfile))
	if err != nil {
		http.Error(w, "Profile exceeds limit", 413)
		return
	}
	if _, valid := plan.InspectProfile(body); !valid {
		http.Error(w, "Invalid sealed profile", 400)
		return
	}
	p.models.writes.Lock()
	defer p.models.writes.Unlock()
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
		p.models.record(id, "saved")
	}
	w.WriteHeader(204)
}
