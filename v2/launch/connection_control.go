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
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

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
		result(w, 200, map[string]any{"assignments": byConnection, "accounts": t.connectionUsage(time.Now()), "host": os.Getenv("HORNHOOF_MANAGER_HOST"), "owner": owner})
		return
	}
	trimmed := strings.TrimPrefix(r.URL.Path, "/api/team/connections/")
	id, usage := strings.CutSuffix(trimmed, "/usage")
	if r.Method != "GET" && (usage || r.Method != "DELETE") {
		result(w, 405, nil)
		return
	}
	if !registeredConnection(w, r, t.models.catalog, id) {
		return
	}
	if usage {
		t.usageDetail(w, r, id)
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
