package main

import (
	"bytes"
	"testing"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func TestTrackerChoiceReadOnly(t *testing.T) {
	d, a := trackerProject(t)
	a.team.models.set(plan.LocalModel, modelConnection{Model: "fixture"})
	if w := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"local_model"}`); w.Code != 204 {
		t.Fatal(w.Code)
	}
	original := []byte(`[{"id":"msg_test","provider":"local_model","state":"running","text":"active"}]`)
	if err := d.WriteFile(transcript, original); err != nil {
		t.Fatal(err)
	}
	b := newApplication(d, "restart")
	b.team.models.set(plan.LocalModel, modelConnection{Model: "fixture"})
	w := roomCall(b.local, "GET", trackerPath, "")
	if w.Code != 200 {
		t.Fatal(w.Code)
	}
	got, err := d.ReadFile(transcript)
	if err != nil || !bytes.Equal(got, original) {
		t.Fatal("opening tracker mutated conversation")
	}
}
