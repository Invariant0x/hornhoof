package main

import (
	"encoding/json"
	"strings"
	"testing"
)

func TestEndpointChoice(t *testing.T) {
	m := &agentModels{}
	id := "local_model"
	x := modelConnection{Model: "qa", Key: "secret-marker", BaseURL: "http://host.fixture"}
	m.set(id, x)
	first := m.endpointChoices()[id]

	// Stable version on identical set
	m.set(id, x)
	second := m.endpointChoices()[id]
	if first != second {
		t.Fatal("unstable identity")
	}

	// Key change rotates version
	x.Key = "rotated-key"
	m.set(id, x)
	rotated := m.endpointChoices()[id]
	if rotated == first {
		t.Fatal("key change did not rotate version")
	}

	// Forget drops the entry
	m.forget(id)
	if _, ok := m.endpointChoices()[id]; ok {
		t.Fatal("forget did not drop entry")
	}

	// Re-set for marshal check
	m.set(id, x)
	b, _ := json.Marshal(m.endpointChoices())
	s := string(b)
	if strings.Contains(s, "secret-marker") || strings.Contains(s, "rotated-key") {
		t.Fatal("marshal contains key")
	}
	if strings.Contains(s, "host.fixture") {
		t.Fatal("marshal contains URL")
	}
}

func TestEndpointHTTP(t *testing.T) {
	_, app := trackerProject(t)
	m := app.team.models
	id := "local_model"
	x := modelConnection{Model: "test", Key: "before"}
	m.set(id, x)
	v := m.endpointChoices()[id].Version
	x.Key = "after"
	m.set(id, x)
	b, _ := json.Marshal(map[string]string{"provider": id, "expectedProvider": "", "targetVersion": v})
	w := roomCall(app.local, "PUT", "/api/agents/orchestrator/connection", string(b))
	if w.Code != 409 {
		t.Fatalf("expected 409, got %d", w.Code)
	}
}
