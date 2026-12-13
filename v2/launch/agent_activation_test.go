package main

import (
	"encoding/json"
	"strings"
	"testing"
)

func TestActivationChange(t *testing.T) {
	_, app := trackerProject(t)
	r := app.team.room(teamAgent{ID: "orchestrator"}).sessions
	m := app.team.models

	id := "local_model"
	conf := modelConnection{Model: "qa", Key: "before"}
	m.set(id, conf)

	e, ok := m.activation(id)
	if !ok || e.version == "" {
		t.Fatal("no activation")
	}
	proof := r.modelToken(id, e.version)

	// Re-set identical preserves proof.
	m.set(id, conf)
	e2, _ := m.activation(id)
	if e2.version != e.version {
		t.Fatal("identical re-set changed version")
	}
	if r.modelToken(id, e2.version) != proof {
		t.Fatal("identical re-set changed proof")
	}

	// Key-only rotation changes proof.
	conf.Key = "after"
	m.set(id, conf)
	e3, _ := m.activation(id)
	if e3.version == e.version {
		t.Fatal("key rotation did not change version")
	}
	newProof := r.modelToken(id, e3.version)
	if newProof == proof {
		t.Fatal("key rotation did not change proof")
	}

	// Removal and reconnect rotates again.
	m.forget(id)
	m.set(id, conf)
	e4, _ := m.activation(id)
	if e4.version == e3.version {
		t.Fatal("removal+reconnect did not rotate version")
	}
	if r.modelToken(id, e4.version) == newProof {
		t.Fatal("removal+reconnect did not rotate proof")
	}
}

func TestSavedEndpointRevision(t *testing.T) {
	rev := "abc123"
	conf := modelConnection{Model: "qa", revision: rev}
	data, err := json.Marshal(conf)
	if err != nil {
		t.Fatal(err)
	}
	s := string(data)
	if strings.Contains(s, rev) {
		t.Fatal("revision leaked in JSON")
	}
	if strings.Contains(s, "revision") {
		t.Fatal("revision field leaked in JSON")
	}
}
