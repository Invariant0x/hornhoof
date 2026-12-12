package main

import (
	"archive/tar"
	"compress/gzip"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type agentModels struct {
	onChange func(string)
	mu       sync.RWMutex
	writes   sync.Mutex
	active   map[string]modelConnection
	catalog  *plan.Catalog
	attempts sync.Map
}

func (a *agentModels) allProviders() []plan.Provider {
	if a.catalog != nil {
		return a.catalog.Providers()
	}
	return plan.Providers
}

func (a *agentModels) forget(id string) {
	a.mu.Lock()
	delete(a.active, id)
	a.mu.Unlock()
	if a.onChange != nil {
		a.onChange(id)
	}
}
func (a *agentModels) set(id string, m modelConnection) {
	a.mu.Lock()
	if a.active == nil {
		a.active = map[string]modelConnection{}
	}
	old, had := a.active[id]
	a.active[id] = m
	a.mu.Unlock()
	if had && old != m && a.onChange != nil {
		a.onChange(id)
	}
}
func (a *agentModels) get(id string) (modelConnection, bool) {
	a.mu.RLock()
	defer a.mu.RUnlock()
	m, ok := a.active[id]
	return m, ok
}
func (a *agentModels) available(id string) bool { _, ok := a.get(id); return ok }
func (a *agentModels) providers() []plan.Provider {
	result := []plan.Provider{}
	for _, p := range a.allProviders() {
		if a.available(p.ID) {
			result = append(result, p)
		}
	}
	return result
}
func agentClient(id string) *http.Client {
	return &http.Client{Transport: modelTransport(plan.ProviderID(id) == plan.LocalModel), Timeout: 90 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
}

// Only the Docker owner can restore a connection. Bind it to the exact sealed record opened on the host.
func (a *agentModels) unlock(store projectStore, id string, r *http.Request) int {
	sealed, err := store.ReadFile(plan.ProfileFile(id))
	if err != nil || fmt.Sprintf("%x", sha256.Sum256(sealed)) != r.Header.Get("If-Match") {
		return 409
	}
	gz, err := gzip.NewReader(io.LimitReader(r.Body, plan.MaxProfile))
	if err != nil {
		return 400
	}
	defer gz.Close()
	ar := tar.NewReader(gz)
	entry, err := ar.Next()
	if err != nil || entry.Size > 16384 || entry.Size <= 0 {
		return 400
	}
	var m modelConnection
	switch {
	case plan.ProviderID(id) == "glm" && entry.Name == "glm-key":
		b, e := io.ReadAll(ar)
		if e != nil {
			return 400
		}
		m.Key = string(b)
	case plan.ProviderID(id) != "glm" && plan.LoginMethod(id) == plan.ModelLogin && entry.Name == "model-connection.json":
		if json.NewDecoder(ar).Decode(&m) != nil {
			return 400
		}
	default:
		return 400
	}
	if !m.normalize(id) {
		return 400
	}
	a.set(id, m)
	return 204
}

func unlockAgent(id, digest, grant string) error {
	req, err := http.NewRequest("PATCH", "http://127.0.0.1:8080/api/plan-profile/"+id, io.LimitReader(os.Stdin, plan.MaxProfile))
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+grant)
	req.Header.Set("If-Match", digest)
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 204 {
		return fmt.Errorf("could not activate model (%d)", res.StatusCode)
	}
	return nil
}
