package main

import (
	"encoding/json"
	"testing"
)

func TestAgentChoiceIsolation(t *testing.T) {
	d, a := trackerProject(t)
	choices := map[string]string{}
	for _, agent := range []string{"orchestrator", "head-operations"} {
		p, err := a.team.models.catalog.Add("local_model", agent)
		if err != nil {
			t.Fatal(err)
		}
		a.team.models.set(p.ID, modelConnection{Model: agent})
		path := "/api/agents/" + agent
		if w := roomCall(a.local, "PUT", path+"/connection", `{"provider":"`+p.ID+`"}`); w.Code != 204 {
			t.Fatal(path, w.Code)
		}
		choices[path+"/conversation"] = p.ID
	}
	choices["/api/orchestrator"] = choices["/api/agents/orchestrator/conversation"]
	b := newApplication(d, "restart")
	for path, want := range choices {
		w := roomCall(b.local, "GET", path, "")
		var v roomView
		if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &v) != nil || v.SelectedProvider != want {
			t.Fatal(path, w.Code, v.SelectedProvider)
		}
	}
}

func TestRejectStaleAccount(t *testing.T) {
	d, a := trackerProject(t)
	p1, e := a.team.models.catalog.Add("local_model", "Spare")
	if e != nil {
		t.Fatal(e)
	}
	a.team.models.set(p1.ID, modelConnection{Model: "example"})

	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p1.ID+`"}`); w.Code != 204 {
		t.Fatalf("set connection: HTTP %d", w.Code)
	}

	b := newApplication(d, "restart")
	p2, e := b.team.models.catalog.Add("custom_api", "Custom")
	if e != nil {
		t.Fatal(e)
	}
	b.team.models.set(p2.ID, modelConnection{Model: "custom"})

	w := roomCall(b.local, "GET", "/api/orchestrator", "")
	var v struct{ SelectedProvider string }
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &v) != nil || v.SelectedProvider != p1.ID {
		t.Fatal("lost selectedProvider", w.Code, v.SelectedProvider)
	}

	b.team.room(teamAgent{ID: "orchestrator"}).busy = true

	w = roomCall(b.local, "POST", "/api/orchestrator", `{"id":"msg_check","text":"test","provider":"`+p2.ID+`"}`)
	if w.Code != 409 {
		t.Fatalf("expected 409 for stale provider, got %d", w.Code)
	}

	if w := roomCall(b.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p2.ID+`"}`); w.Code != 204 {
		t.Fatalf("explicit switch failed: HTTP %d", w.Code)
	}
}
