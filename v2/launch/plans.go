package main

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/http"
	"os"
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

// This boot's proof is visible only to the local Docker owner via docker exec.
const planProofFile = "/dev/shm/hornhoof-plan-proof"

type attempt struct {
	Stage string `json:"stage"`
	At    int64  `json:"at"`
}

type planProfiles struct {
	store         projectStore
	proof         string
	models        *agentModels
	browserLogin  bool
	terminalLogin []string
}

func planRoutes(mux *http.ServeMux, store projectStore, proof string, models *agentModels) {
	p := &planProfiles{store: store, proof: proof, models: models}
	catalog, _ := plan.OpenCatalog(store)
	models.catalog = catalog
	keys := deviceRoutes(mux, p)
	p.browserLogin = len(keys["codex"]) == 32
	modelRoutes(mux, store, keys, models)
	consoleRoutes(mux, store, proof, catalog)
	for _, prov := range plan.Providers {
		if prov.Method == plan.ConsoleLogin && len(keys[prov.ID]) == 32 {
			p.terminalLogin = append(p.terminalLogin, prov.ID)
		}
	}
	mux.HandleFunc("/api/plans", p.list)
	mux.HandleFunc("/api/plan-profile/", p.profile)
	mux.HandleFunc("/api/connections", p.connections)
	mux.HandleFunc("/api/login-terminal/", p.loginTerminal(keys))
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
		limit, valid := plan.InspectProfile(header)
		switch {
		case err != nil || !valid:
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
		Limits        map[string]plan.UsageLimit `json:"limits,omitempty"`
		Pending       []string                   `json:"pending"`
		Browser       bool                       `json:"browserLogin"`
		Activity      map[string]attempt         `json:"activity"`
		Providers     []plan.Provider            `json:"providers"`
		Connected     []string                   `json:"connected"`
		Ready         []string                   `json:"ready"`
		Unreadable    []string                   `json:"unreadable"`
		Instance      string                     `json:"instance"`
		AgentModels   bool                       `json:"agentModels"`
		HostOS        string                     `json:"hostOS,omitempty"`
		TerminalLogin []string                   `json:"terminalLogin,omitempty"`
	}{limits, pending, p.browserLogin, activity, providers, connected, ready, unreadable, plan.Instance(p.proof), true, os.Getenv("HORNHOOF_MANAGER_OS"), p.terminalLogin})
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

func profileRevision(sealed []byte) string {
	return fmt.Sprintf("%x", sha256.Sum256(sealed))
}

func profileMatches(digest string, sealed []byte) bool {
	return digest == profileRevision(sealed)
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
		if plan.ProviderID(id) == "codex" || plan.LoginMethod(id) == plan.ConsoleLogin {
			p.refreshRates(w, r, id)
			return
		}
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

func (p *planProfiles) refreshRates(w http.ResponseWriter, r *http.Request, id string) {
	archive, err := io.ReadAll(io.LimitReader(r.Body, plan.MaxProfile+1))
	if err != nil || len(archive) == 0 || int64(len(archive)) > plan.MaxProfile {
		http.Error(w, "Conflict", 409)
		return
	}
	defer clear(archive)
	digest := r.Header.Get("If-Match")
	sealed, err := p.store.ReadFile(plan.ProfileFile(id))
	if err != nil || !profileMatches(digest, sealed) {
		http.Error(w, "Conflict", 409)
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 20*time.Second)
	defer cancel()
	snapshot, err := device.ReadRates(ctx, p.store, plan.ProviderID(id), bytes.NewReader(archive))
	if err != nil {
		if errors.Is(err, device.ErrUsageLogin) && ctx.Err() == nil {
			p.models.writes.Lock()
			raw, e := p.store.ReadFile(plan.ProfileFile(id))
			if e == nil && profileMatches(digest, raw) {
				p.models.mu.Lock()
				if ctx.Err() == nil {
					p.models.markUsageLoginLocked(id)
				}
				p.models.mu.Unlock()
			}
			p.models.writes.Unlock()
		}
		http.Error(w, "Service unavailable", 503)
		return
	}
	w.WriteHeader(p.publishRates(id, digest, snapshot, archive))
}

func (p *planProfiles) publishRates(id, digest string, snapshot device.RateSnapshot, archive []byte) int {
	public, err := plan.PublicKey(plan.ScopedKey([]byte(p.proof), "rates/"+id+"/"+digest))
	if err != nil {
		return 503
	}
	sealedArchive, err := plan.SealBrowser(public, archive)
	if err != nil {
		return 503
	}
	p.models.writes.Lock()
	defer p.models.writes.Unlock()
	again, err := p.store.ReadFile(plan.ProfileFile(id))
	if err != nil || !profileMatches(digest, again) {
		return 409
	}
	p.models.rememberRates(id, snapshot, time.Now())
	p.registerRateWatch(id, digest, sealedArchive)
	return 204
}

func (p *planProfiles) openScoped(id, digest string, sealedArchive []byte) ([]byte, error) {
	disk, err := p.store.ReadFile(plan.ProfileFile(id))
	if err != nil || !profileMatches(digest, disk) {
		return nil, errors.New("profile changed")
	}
	key := plan.ScopedKey([]byte(p.proof), "rates/"+id+"/"+digest)
	return plan.OpenBrowser(key, sealedArchive)
}

func (p *planProfiles) registerRateWatch(id, digest string, sealedArchive []byte) {
	read := func(ctx context.Context) (device.RateSnapshot, error) {
		plain, err := p.openScoped(id, digest, sealedArchive)
		if err != nil {
			return device.RateSnapshot{}, err
		}
		defer clear(plain)
		return device.ReadRates(ctx, p.store, plan.ProviderID(id), bytes.NewReader(plain))
	}
	var opts func(context.Context) ([]device.ModelOption, error)
	if plan.ProviderID(id) == "antigravity" || plan.ProviderID(id) == "codex" {
		opts = func(ctx context.Context) ([]device.ModelOption, error) {
			plain, err := p.openScoped(id, digest, sealedArchive)
			if err != nil {
				return nil, err
			}
			defer clear(plain)
			return device.ReadOptions(ctx, p.store, plan.ProviderID(id), bytes.NewReader(plain))
		}
	}
	p.models.watchRates(id, read, opts)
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
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, plan.MaxProfile))
	if err != nil {
		http.Error(w, "Profile exceeds limit", 413)
		return
	}
	switch p.saveProfile(id, body) {
	case 400:
		http.Error(w, "Invalid sealed profile", 400)
	case 413:
		http.Error(w, "Profile exceeds limit", 413)
	case 500:
		http.Error(w, "Could not store profile", 500)
	default:
		w.WriteHeader(204)
	}
}

func (p *planProfiles) saveProfile(id string, body []byte) int {
	if int64(len(body)) > plan.MaxProfile {
		return 413
	}
	if _, valid := plan.InspectProfile(body); !valid {
		return 400
	}
	file := plan.ProfileFile(id)
	p.models.writes.Lock()
	defer p.models.writes.Unlock()
	if body[0] == plan.PendingEnvelope {
		exists, e := p.store.Exists(file)
		if e != nil {
			return 500
		}
		if exists {
			return 204
		}
	}
	if err := p.store.WriteFile(file, body); err != nil {
		return 500
	}
	p.models.forget(id)
	if body[0] != plan.PendingEnvelope {
		p.models.record(id, "saved")
	}
	return 204
}
