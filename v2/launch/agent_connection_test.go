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

func TestViewerLifetime(t *testing.T) {
	_, a := trackerProject(t)
	p1, err := a.team.models.catalog.Add("local_model", "ViewerLocal")
	if err != nil {
		t.Fatal(err)
	}
	a.team.models.set(p1.ID, modelConnection{Model: "local_model"})
	p2, err := a.team.models.catalog.Add("custom_api", "ViewerCustom")
	if err != nil {
		t.Fatal(err)
	}
	a.team.models.set(p2.ID, modelConnection{Model: "custom_api"})

	r := a.team.room(teamAgent{ID: "orchestrator"})

	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p1.ID+`"}`); w.Code != 204 {
		t.Fatal("initial choice", w.Code)
	}

	changed, release, ok := r.watchConnection(p1.ID)
	if !ok {
		t.Fatal("watchConnection not ok")
	}
	defer release()

	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p1.ID+`"}`); w.Code != 204 {
		t.Fatal("same id choice", w.Code)
	}
	select {
	case <-changed:
		t.Fatal("same id should not close channel")
	default:
	}

	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p2.ID+`"}`); w.Code != 204 {
		t.Fatal("different provider choice", w.Code)
	}
	select {
	case <-changed:
	default:
		t.Fatal("different provider should close channel")
	}
}

func TestStaleAssignment(t *testing.T) {
	d, a := trackerProject(t)
	p1, err := a.team.models.catalog.Add("local_model", "First")
	if err != nil {
		t.Fatal(err)
	}
	a.team.models.set(p1.ID, modelConnection{Model: "first"})
	p2, err := a.team.models.catalog.Add("local_model", "Second")
	if err != nil {
		t.Fatal(err)
	}
	a.team.models.set(p2.ID, modelConnection{Model: "second"})

	// First assignment with empty expectedProvider succeeds.
	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p1.ID+`","expectedProvider":""}`); w.Code != 204 {
		t.Fatalf("first assignment: expected 204, got %d", w.Code)
	}

	// Stale second assignment with wrong expectedProvider gets conflict.
	w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p2.ID+`","expectedProvider":""}`)
	if w.Code != 409 {
		t.Fatalf("stale assignment: expected 409, got %d", w.Code)
	}

	// readConnection shows original provider persisted.
	got, err := readConnection(d, "orchestrator")
	if err != nil {
		t.Fatal(err)
	}
	if got != p1.ID {
		t.Fatalf("readConnection: expected %s, got %s", p1.ID, got)
	}

	// Explicit retry with correct expectedProvider succeeds.
	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"`+p2.ID+`","expectedProvider":"`+p1.ID+`"}`); w.Code != 204 {
		t.Fatalf("explicit retry: expected 204, got %d", w.Code)
	}
}
