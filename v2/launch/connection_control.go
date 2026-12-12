package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"sort"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func (t *companyService) controlConnection(w http.ResponseWriter, r *http.Request, d directory) {
	if r.Method != "GET" && r.Method != "DELETE" {
		result(w, 405, nil)
		return
	}
	id := strings.TrimPrefix(r.URL.Path, "/api/team/connections/")
	if !registeredConnection(w, r, t.models.catalog, id) {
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

func (t *companyService) assignedAgents(d directory, id string) ([]teamAgent, error) {
	list := []teamAgent{}
	for _, a := range d.Agents {
		chosen, err := readConnection(t.disk, a.ID)
		if err != nil {
			return nil, err
		}
		if chosen == id {
			list = append(list, a)
		}
	}
	return list, nil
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
	agents, err := t.assignedAgents(d, id)
	if err != nil {
		return 500, nil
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
