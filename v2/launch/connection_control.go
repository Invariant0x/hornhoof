package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"os"
	"sort"
	"strconv"
	"strings"
	"time"
	"unicode"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

// connectionAgentResponse embeds teamAgent and adds busy/model fields for the GET /api/team/connections response.
type connectionAgentResponse struct {
	teamAgent
	Busy  bool   `json:"busy"`
	Model string `json:"model,omitempty"`
}

func (t *companyService) controlConnection(w http.ResponseWriter, r *http.Request, d directory, owner string) {
	if r.URL.Path == "/api/team/connections" {
		if r.Method != "GET" {
			result(w, 405, nil)
			return
		}
		byConnection, err := t.assignments(d)
		if err != nil {
			result(w, 500, nil)
			return
		}
		enriched := t.assignedEmployees(byConnection)
		audiences, err := t.access.allAudiences(d)
		if err != nil {
			result(w, 500, nil)
			return
		}
		now := time.Now()
		w.Header().Set("Cache-Control", "no-store")
		result(w, 200, map[string]any{"assignments": enriched, "endpointChoices": t.models.endpointChoices(), "accounts": t.connectionUsage(now), "rates": t.models.rateReadings(now), "lastRates": t.models.lastRates(now), "modelCatalogues": t.models.modelCatalogues(), "signInRequired": t.models.signInRequired(), "host": os.Getenv("HORNHOOF_MANAGER_HOST"), "owner": owner, "departments": d.Departments, "audiences": audiences})
		return
	}
	if r.URL.Path == "/api/team/connections/rates" {
		if r.Method != "GET" {
			result(w, 405, nil)
			return
		}
		now := time.Now()
		result(w, 200, map[string]any{"rates": t.models.rateReadings(now), "lastRates": t.models.lastRates(now), "modelCatalogues": t.models.modelCatalogues(), "signInRequired": t.models.signInRequired(), "pending": t.models.refreshDue(now)})
		return
	}
	trimmed := strings.TrimPrefix(r.URL.Path, "/api/team/connections/")
	id, rest, _ := strings.Cut(trimmed, "/")
	action := strings.TrimSuffix(rest, "/")
	if action != "" && action != "usage" && action != "access" && action != "models" && action != "models/check" {
		result(w, 404, nil)
		return
	}
	if action != "" && rest != action {
		result(w, 404, nil)
		return
	}
	if action == "models" {
		if r.Method != "GET" {
			result(w, 405, nil)
			return
		}
	} else if action == "models/check" {
		if r.Method != "POST" {
			result(w, 405, nil)
			return
		}
	} else if r.Method != "GET" && (action == "usage" || (action != "access" && r.Method != "DELETE")) {
		result(w, 405, nil)
		return
	}
	if !registeredConnection(w, r, t.models.catalog, id) {
		return
	}
	if action == "usage" {
		t.usageDetail(w, r, id)
		return
	}
	if action == "access" {
		t.accessAction(w, r, d, id)
		return
	}
	if action == "models/check" {
		t.modelsCheckAction(w, r, id)
		return
	}
	if action == "models" {
		opts, status := t.models.modelOptions(r.Context(), id)
		if status != 200 {
			result(w, status, nil)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		result(w, 200, map[string]any{"models": opts})
		return
	}
	var confirmation string
	if r.Method == "DELETE" {
		var body struct {
			Confirmation string `json:"confirmation"`
		}
		if !decode(w, r, &body) {
			return
		}
		confirmation = body.Confirmation
	}
	status, value := t.connectionResult(d, id, r.Method, confirmation)
	result(w, status, value)
}

// assignedEmployees enriches agent lists with busy and model status.
func (t *companyService) assignedEmployees(byConnection map[string][]teamAgent) map[string][]connectionAgentResponse {
	enriched := make(map[string][]connectionAgentResponse, len(byConnection))
	for conn, agents := range byConnection {
		mc, hasModel := t.models.get(conn)
		list := make([]connectionAgentResponse, len(agents))
		for i, a := range agents {
			list[i] = connectionAgentResponse{teamAgent: a}
			if room := t.roomForRead(a.ID); room != nil {
				room.mu.Lock()
				if room.busy {
					for _, turn := range room.pending {
						if turn.State == "running" && turn.Provider == conn {
							list[i].Busy = true
							break
						}
					}
				}
				room.mu.Unlock()
			}
			if hasModel {
				list[i].Model = mc.Model
			}
		}
		enriched[conn] = list
	}
	return enriched
}

// roomForRead returns the existing room pointer for an agent without creating one.
func (t *companyService) roomForRead(agentID string) *agentRoom {
	t.mu.Lock()
	r := t.rooms[agentID]
	t.mu.Unlock()
	return r
}

func (t *companyService) modelsCheckAction(w http.ResponseWriter, r *http.Request, id string) {
	var body struct {
		Model  string `json:"model"`
		Effort string `json:"effort"`
	}
	if !decode(w, r, &body) {
		return
	}
	if body.Model == "" || len(body.Model) > 80 || len(body.Effort) > 32 ||
		body.Model != strings.TrimSpace(body.Model) ||
		strings.IndexFunc(body.Model, unicode.IsControl) >= 0 ||
		(body.Effort != "" && (body.Effort != strings.TrimSpace(body.Effort) || strings.IndexFunc(body.Effort, unicode.IsControl) >= 0)) {
		result(w, 400, nil)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	status, deadline := t.models.nativeChoiceExpiry(r.Context(), id, body.Model, body.Effort)
	if status == 200 {
		remaining := time.Until(deadline).Milliseconds()
		if remaining <= 0 {
			result(w, 409, nil)
			return
		}
		w.Header().Set("X-Hornhoof-Quota-Ms", strconv.FormatInt(remaining, 10))
		result(w, 204, nil)
		return
	}
	result(w, status, nil)
}

func (t *companyService) accessAction(w http.ResponseWriter, r *http.Request, d directory, id string) {
	switch r.Method {
	case "GET":
		audience, err := t.access.connectionAudience(id)
		if err != nil {
			result(w, 500, nil)
			return
		}
		result(w, 200, audience)
	case "PUT":
		var desired connectionAudience
		if !decode(w, r, &desired) {
			return
		}
		t.models.writes.Lock()
		defer t.models.writes.Unlock()
		result(w, t.access.setConnectionAudience(id, desired, d), nil)
	default:
		result(w, 405, nil)
	}
}

func (t *companyService) assignments(d directory) (map[string][]teamAgent, error) {
	byConnection := map[string][]teamAgent{}
	for _, a := range d.Agents {
		chosen, err := readConnection(t.disk, a.ID)
		if err != nil {
			return nil, err
		}
		if chosen != "" {
			byConnection[chosen] = append(byConnection[chosen], a)
		}
	}
	return byConnection, nil
}

func connectionToken(proof, id string, agents []teamAgent, sealed []byte) string {
	ids := make([]string, len(agents))
	for i, a := range agents {
		ids[i] = a.ID
	}
	sort.Strings(ids)
	scope, _ := json.Marshal([]any{id, ids, sha256.Sum256(sealed)})
	return plan.Grant(proof, string(scope))
}

func (t *companyService) connectionResult(d directory, id, method, confirmation string) (int, any) {
	if method == "DELETE" {
		t.models.writes.Lock()
		defer t.models.writes.Unlock()
	}
	byConnection, err := t.assignments(d)
	if err != nil {
		return 500, nil
	}
	agents := byConnection[id]
	if agents == nil {
		agents = []teamAgent{}
	}
	sealed, err := t.disk.ReadFile(plan.ProfileFile(id))
	if errors.Is(err, fs.ErrNotExist) {
		if method == "GET" {
			return 200, map[string]any{"agents": agents}
		}
		return 404, nil
	}
	if err != nil {
		return 500, nil
	}
	token := connectionToken(t.proof, id, agents, sealed)
	if method == "GET" {
		return 200, map[string]any{"agents": agents, "confirmation": token}
	}
	if a, ok := t.models.activity(id); ok && a.Stage == "connecting" {
		return 409, nil
	}
	if !hmac.Equal([]byte(confirmation), []byte(token)) {
		return 409, nil
	}
	if err := t.disk.RemoveFile(plan.ProfileFile(id)); err != nil {
		return 507, nil
	}
	t.models.attempts.Delete(id)
	t.models.forget(id)
	return 204, nil
}
