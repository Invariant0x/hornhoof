package main

import (
	"archive/tar"
	"compress/gzip"
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"net/http"
	"os"
	"slices"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

const rateRefreshAfter = 3 * time.Minute
const rateFreshFor = 5 * time.Minute

type rateReading struct {
	snapshot     device.RateSnapshot
	at           time.Time
	recheckUntil int64
}

func (r rateReading) fresh(now time.Time) bool {
	if r.at.IsZero() || r.at.After(now) {
		return false
	}
	return now.Sub(r.at) < rateFreshFor
}

type rateWatch struct {
	read       func(context.Context) (device.RateSnapshot, error)
	options    func(context.Context) ([]device.ModelOption, error)
	next       time.Time
	listing    bool
	needsLogin bool
}

type endpointChoice struct {
	Model   string `json:"model"`
	Version string `json:"version"`
}

type activeEntry struct {
	connection modelConnection
	version    string
}

type agentModels struct {
	onChange    func(string)
	mu          sync.RWMutex
	writes      sync.Mutex
	active      map[string]activeEntry
	catalog     *plan.Catalog
	attempts    sync.Map
	rates       map[string]rateReading
	watches     map[string]*rateWatch
	busy        bool
	activeLists int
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
	delete(a.rates, id)
	delete(a.watches, id)
	a.mu.Unlock()
	if a.onChange != nil {
		a.onChange(id)
	}
}
func (a *agentModels) set(id string, m modelConnection) {
	a.mu.Lock()
	if a.active == nil {
		a.active = map[string]activeEntry{}
	}
	old, had := a.active[id]
	if !had || old.connection != m {
		a.active[id] = activeEntry{connection: m, version: rand.Text()}
	}
	delete(a.rates, id)
	delete(a.watches, id)
	a.mu.Unlock()
	if had && old.connection != m && a.onChange != nil {
		a.onChange(id)
	}
}
func (a *agentModels) activation(id string) (activeEntry, bool) {
	a.mu.RLock()
	defer a.mu.RUnlock()
	e, ok := a.active[id]
	return e, ok
}
func (a *agentModels) get(id string) (modelConnection, bool) {
	e, ok := a.activation(id)
	return e.connection, ok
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
func (a *agentModels) endpointChoices() map[string]endpointChoice {
	a.mu.RLock()
	defer a.mu.RUnlock()
	result := map[string]endpointChoice{}
	for id, e := range a.active {
		if plan.LoginMethod(id) == plan.ModelLogin {
			result[id] = endpointChoice{Model: e.connection.Model, Version: e.version}
		}
	}
	return result
}
func agentClient(id string) *http.Client {
	return &http.Client{Transport: modelTransport(plan.ProviderID(id) == plan.LocalModel), Timeout: 90 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
}

func cloneRates(s device.RateSnapshot) device.RateSnapshot {
	out := s
	out.Windows = maps.Clone(s.Windows)
	out.Groups = slices.Clone(s.Groups)
	for i := range out.Groups {
		out.Groups[i].Windows = maps.Clone(s.Groups[i].Windows)
	}
	return out
}

func (a *agentModels) rememberRates(id string, snapshot device.RateSnapshot, at time.Time) {
	if len(snapshot.Windows) == 0 {
		return
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.rates == nil {
		a.rates = map[string]rateReading{}
	}
	a.rates[id] = rateReading{
		snapshot:     cloneRates(snapshot),
		at:           at,
		recheckUntil: 0,
	}
}

type lastRateEntry struct {
	At           int64               `json:"at"`
	Snapshot     device.RateSnapshot `json:"snapshot"`
	RecheckUntil int64               `json:"recheckUntil,omitempty"`
}

func (a *agentModels) lastRates(now time.Time) map[string]lastRateEntry {
	a.mu.Lock()
	defer a.mu.Unlock()
	result := map[string]lastRateEntry{}
	for id, r := range a.rates {
		w := a.watches[id]
		if w == nil {
			continue
		}
		if w.needsLogin {
			result[id] = lastRateEntry{At: r.at.UnixMilli(), Snapshot: cloneRates(r.snapshot)}
			continue
		}
		if r.fresh(now) {
			continue
		}
		if r.recheckUntil == 0 {
			r.recheckUntil = now.Add(5 * time.Minute).UnixMilli()
			a.rates[id] = r
		}
		result[id] = lastRateEntry{At: r.at.UnixMilli(), Snapshot: cloneRates(r.snapshot), RecheckUntil: r.recheckUntil}
	}
	return result
}

func (a *agentModels) signInRequired() map[string]bool {
	a.mu.RLock()
	defer a.mu.RUnlock()
	result := map[string]bool{}
	for id, w := range a.watches {
		if w != nil && w.needsLogin {
			result[id] = true
		}
	}
	return result
}

func (a *agentModels) markUsageLoginLocked(id string) {
	if a.watches == nil {
		a.watches = map[string]*rateWatch{}
	}
	a.watches[id] = &rateWatch{needsLogin: true}
}

func (a *agentModels) modelCatalogues() map[string]bool {
	a.mu.RLock()
	defer a.mu.RUnlock()
	result := map[string]bool{}
	for id, w := range a.watches {
		if w != nil && w.options != nil {
			result[id] = true
		}
	}
	return result
}

func (a *agentModels) rateReadings(now time.Time) map[string]device.RateSnapshot {
	a.mu.RLock()
	defer a.mu.RUnlock()
	result := map[string]device.RateSnapshot{}
	for id, r := range a.rates {
		if !r.fresh(now) {
			continue
		}
		if w := a.watches[id]; w != nil && w.needsLogin {
			continue
		}
		snapshot := cloneRates(r.snapshot)
		snapshot.CheckedAt = r.at.UnixMilli()
		result[id] = snapshot
	}
	return result
}

func earliestResetIn(windows map[string]device.Window, at time.Time, earliest time.Time) time.Time {
	for _, w := range windows {
		if w.ResetsAt > 0 {
			t := time.Unix(w.ResetsAt, 0)
			if t.After(at) && t.Before(earliest) {
				earliest = t
			}
		}
	}
	return earliest
}

func nextRateRead(at time.Time, snapshot device.RateSnapshot) time.Time {
	next := at.Add(rateRefreshAfter)
	next = earliestResetIn(snapshot.Windows, at, next)
	for _, g := range snapshot.Groups {
		next = earliestResetIn(g.Windows, at, next)
	}
	return next
}

func (a *agentModels) watchRates(id string, read func(context.Context) (device.RateSnapshot, error), opts ...func(context.Context) ([]device.ModelOption, error)) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.watches == nil {
		a.watches = map[string]*rateWatch{}
	}
	var next time.Time
	if r, ok := a.rates[id]; ok {
		next = nextRateRead(r.at, r.snapshot)
	} else {
		next = time.Now()
	}
	w := &rateWatch{read: read, next: next}
	if len(opts) > 0 {
		w.options = opts[0]
	}
	a.watches[id] = w
}

func (a *agentModels) modelOptions(ctx context.Context, id string) ([]device.ModelOption, int) {
	if ctx.Err() != nil {
		return nil, 503
	}
	a.mu.Lock()
	w, ok := a.watches[id]
	if !ok || w == nil || w.options == nil || w.listing || a.activeLists >= 2 {
		a.mu.Unlock()
		return nil, 409
	}
	fn := w.options
	w.listing = true
	a.activeLists++
	a.mu.Unlock()

	inner, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	opts, err := fn(inner)

	a.mu.Lock()
	w.listing = false
	a.activeLists--
	cur, still := a.watches[id]
	if !still || cur != w {
		a.mu.Unlock()
		return nil, 409
	}
	a.mu.Unlock()

	if inner.Err() != nil || err != nil || len(opts) == 0 {
		return nil, 503
	}
	return opts, 200
}

func (a *agentModels) checkNativeChoice(ctx context.Context, id, model, effort string) int {
	status, _ := a.nativeChoiceExpiry(ctx, id, model, effort)
	return status
}

func (a *agentModels) nativeChoiceExpiry(ctx context.Context, id, model, effort string) (int, time.Time) {
	a.mu.RLock()
	w, ok := a.watches[id]
	if !ok || w == nil {
		a.mu.RUnlock()
		return 409, time.Time{}
	}
	r, hasRate := a.rates[id]
	if !hasRate || !r.fresh(time.Now()) {
		a.mu.RUnlock()
		return 409, time.Time{}
	}
	a.mu.RUnlock()

	opts, code := a.modelOptions(ctx, id)
	if code != 200 {
		return code, time.Time{}
	}

	a.mu.RLock()
	now := time.Now()
	cur, still := a.watches[id]
	if !still || cur != w {
		a.mu.RUnlock()
		return 409, time.Time{}
	}
	r, hasRate = a.rates[id]
	if !hasRate || !r.fresh(now) {
		a.mu.RUnlock()
		return 409, time.Time{}
	}
	snap := cloneRates(r.snapshot)
	a.mu.RUnlock()

	if ctx.Err() != nil {
		return 503, time.Time{}
	}

	if !device.OfferedChoice(opts, model, effort) {
		return 422, time.Time{}
	}
	expires, ok := snap.AllowanceAt(model, now)
	if !ok {
		return 409, time.Time{}
	}
	deadline := r.at.Add(rateFreshFor)
	if !expires.IsZero() && expires.Before(deadline) {
		deadline = expires
	}
	return 200, deadline
}

func (a *agentModels) refreshDue(now time.Time) bool {
	a.mu.Lock()
	if a.busy {
		a.mu.Unlock()
		return true
	}
	var foundID string
	var foundWatch *rateWatch
	for id, w := range a.watches {
		if w == nil || w.read == nil {
			continue
		}
		if !now.Before(w.next) || w.next.After(now.Add(rateRefreshAfter)) {
			foundID = id
			foundWatch = w
			break
		}
	}
	if foundWatch == nil {
		a.mu.Unlock()
		return false
	}
	a.busy = true
	foundWatch.next = now.Add(time.Minute)
	read := foundWatch.read
	a.mu.Unlock()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		snapshot, err := read(ctx)

		a.mu.Lock()
		if err == nil && len(snapshot.Windows) > 0 {
			if w, ok := a.watches[foundID]; ok && w == foundWatch {
				pub := time.Now()
				if a.rates == nil {
					a.rates = map[string]rateReading{}
				}
				a.rates[foundID] = rateReading{snapshot: cloneRates(snapshot), at: pub, recheckUntil: 0}
				w.next = nextRateRead(pub, snapshot)
			}
		} else if errors.Is(err, device.ErrUsageLogin) && a.watches[foundID] == foundWatch && ctx.Err() == nil {
			a.markUsageLoginLocked(foundID)
		}
		a.busy = false
		a.mu.Unlock()
	}()

	return true
}

// Only the Docker owner can restore a connection. Bind it to the exact sealed record opened on the host.
func (a *agentModels) unlock(store projectStore, id string, r *http.Request) int {
	sealed, err := store.ReadFile(plan.ProfileFile(id))
	if err != nil || !profileMatches(r.Header.Get("If-Match"), sealed) {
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
	m.revision = r.Header.Get("If-Match")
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
