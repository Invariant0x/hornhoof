package main

import (
	"encoding/json"
	"errors"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type failedRemoval struct{ projectStore }

func (failedRemoval) RemoveFile(string) error { return errors.New("test failure") }

func disconnectFixture(t *testing.T, d projectStore) (*application, string) {
	t.Helper()
	a := newApplication(d, "test")
	p, err := a.team.models.catalog.Add("local_model", "Desk")
	if err != nil {
		t.Fatal(err)
	}
	sealed := append([]byte{plan.BrowserEnvelope}, make([]byte, 96)...)
	for _, id := range []string{p.ID, plan.LocalModel} {
		if err := d.WriteFile(plan.ProfileFile(id), sealed); err != nil {
			t.Fatal(err)
		}
		a.team.models.set(id, modelConnection{Model: "fixture"})
	}
	return a, p.ID
}
func TestDisconnectSelection(t *testing.T) {
	d, _ := trackerProject(t)
	a, id := disconnectFixture(t, d)
	connPath := "/api/team/connections/" + id
	w := roomCall(a.local, "GET", connPath, "")
	var preview struct {
		Agents       []teamAgent `json:"agents"`
		Confirmation string      `json:"confirmation"`
	}
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &preview) != nil {
		t.Fatal("preview", w.Code)
	}
	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+id+`"}`); w.Code != 204 {
		t.Fatal("assign", w.Code)
	}
	if w := roomCall(a.local, "DELETE", connPath, `{"confirmation":"`+preview.Confirmation+`"}`); w.Code != 409 {
		t.Fatal("stale delete", w.Code)
	}
	if _, err := d.ReadFile(plan.ProfileFile(id)); err != nil {
		t.Fatal("p profile gone after 409")
	}
	if _, err := d.ReadFile(plan.ProfileFile("local_model")); err != nil {
		t.Fatal("local_model gone after 409")
	}
	w = roomCall(a.local, "GET", connPath, "")
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &preview) != nil {
		t.Fatal("fresh preview", w.Code)
	}
	if len(preview.Agents) != 1 || preview.Agents[0].ID != "orchestrator" {
		t.Fatal("fresh preview agents", len(preview.Agents))
	}
	if w := roomCall(a.local, "DELETE", connPath, `{"confirmation":"`+preview.Confirmation+`"}`); w.Code != 204 {
		t.Fatal("delete", w.Code)
	}
	if _, err := d.ReadFile(plan.ProfileFile(id)); err == nil {
		t.Fatal("p profile still exists")
	}
	if _, err := d.ReadFile(plan.ProfileFile("local_model")); err != nil {
		t.Fatal("local_model removed")
	}
	if a.team.models.available(id) {
		t.Fatal("p still available")
	}
	if !a.team.models.available("local_model") {
		t.Fatal("local_model unavailable")
	}
	b := newApplication(d, "restart")
	w = roomCall(b.local, "GET", "/api/orchestrator", "")
	var v roomView
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &v) != nil || v.SelectedProvider != id {
		t.Fatal("restart", w.Code, v.SelectedProvider)
	}
}

func TestConnectionOwnerAndDiskFailure(t *testing.T) {
	d, _ := trackerProject(t)
	a, id := disconnectFixture(t, failedRemoval{d})
	w := httptest.NewRecorder()
	a.team.teamRequest(w, httptest.NewRequest("GET", "http://localhost:8123/api/team/connections/local_model", nil), person{Owner: true}, false)
	if w.Code != 403 {
		t.Fatal("remote management allowed", w.Code)
	}
	connPath := "/api/team/connections/" + id
	gw := roomCall(a.local, "GET", connPath, "")
	var preview struct {
		Confirmation string `json:"confirmation"`
	}
	if gw.Code != 200 || json.Unmarshal(gw.Body.Bytes(), &preview) != nil {
		t.Fatal("preview", gw.Code)
	}
	if w := roomCall(a.local, "DELETE", connPath, `{"confirmation":"`+preview.Confirmation+`"}`); w.Code != 507 {
		t.Fatal("disk failure", w.Code)
	}
	if _, err := d.ReadFile(plan.ProfileFile(id)); err != nil {
		t.Fatal("profile gone")
	}
	if !a.team.models.available(id) {
		t.Fatal("runtime unavailable")
	}
}

func TestAssignedEmployeeActivity(t *testing.T) {
	d, app := trackerProject(t)
	const id = "head-operations"
	if err := d.WriteFile(connectionFile(id), []byte(`{"provider":"local_model"}`)); err != nil {
		t.Fatal(err)
	}
	app.team.models.set("local_model", modelConnection{Model: "qwen-demo", Key: "fake-key-leak", BaseURL: "https://example.test/local-secret"})
	n := len(app.team.rooms)
	check := func(busy bool) {
		t.Helper()
		w := roomCall(app.local, "GET", "/api/team/connections", "")
		var v struct {
			Assignments map[string][]struct {
				ID         string `json:"id"`
				Department string `json:"department"`
				Model      string `json:"model"`
				Busy       *bool  `json:"busy"`
			} `json:"assignments"`
		}
		if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &v) != nil || len(v.Assignments["local_model"]) != 1 {
			t.Fatal(w.Code)
		}
		p := v.Assignments["local_model"][0]
		if p.ID != id || p.Department != "operations" || p.Model != "qwen-demo" || p.Busy == nil || *p.Busy != busy {
			t.Fatalf("missing real employee activity or model %v", p)
		}
		if strings.Contains(w.Body.String(), "fake-key-leak") || strings.Contains(w.Body.String(), "local-secret") {
			t.Fatal("private configuration in response")
		}
	}
	check(false)
	if len(app.team.rooms) != n {
		t.Fatal("read opened chat")
	}
	room := app.team.room(teamAgent{ID: id, Department: "operations"})
	room.mu.Lock()
	room.busy = true
	room.pending = []agentTurn{{agentInput: agentInput{Provider: "local_model"}, State: "running"}}
	room.mu.Unlock()
	check(true)
	room.mu.Lock()
	room.busy = true
	room.pending = []agentTurn{{agentInput: agentInput{Provider: "other_provider"}, State: "running"}}
	room.mu.Unlock()
	check(false)
}
