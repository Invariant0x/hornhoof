package main

import (
	"encoding/json"
	"strings"
	"testing"
)

func TestQueuedPayerChange(t *testing.T) {
	_, app := trackerProject(t)
	r := app.team.room(teamAgent{ID: "orchestrator"})
	r.busy = true
	conn := modelConnection{Model: "demo", revision: strings.Repeat("a", 64)}
	app.team.models.set("local_model", conn)
	_, status := r.view("qa", &agentInput{ID: "msg_rotate", Provider: "local_model", Text: "hello"}, "owner")
	if status != 200 {
		t.Fatalf("expected 200, got %d", status)
	}
	if len(r.pending) != 1 {
		t.Fatal("expected one bound pending turn")
	}
	if !r.canDeliver(r.pending[0]) {
		t.Fatal("expected canDeliver true")
	}
	conn.revision = strings.Repeat("b", 64)
	app.team.models.set("local_model", conn)
	if r.canDeliver(r.pending[0]) {
		t.Fatal("expected canDeliver false after revision change")
	}
	r.deliver()
	if len(r.pending) != 1 || r.pending[0].State != "interrupted" {
		t.Fatal("expected one interrupted turn")
	}
}

func TestSavedQueueChoice(t *testing.T) {
	d, a := trackerProject(t)
	r := a.team.room(teamAgent{ID: "orchestrator"})
	v := connectionChoice{Provider: "local_model", Revision: strings.Repeat("b", 64)}
	q := agentTurn{agentInput: agentInput{ID: "msg1", Provider: "local_model", Text: "go"}, State: "running", binding: &v, RequestedBy: "owner"}
	if e := r.save([]agentTurn{q}); e != nil {
		t.Fatal(e)
	}
	r2 := newApplication(d, "next").team.room(teamAgent{ID: "orchestrator"})
	if e := r2.load(); e != nil {
		t.Fatal(e)
	}
	if len(r2.pending) != 1 {
		t.Fatal("expected one turn")
	}
	if r2.pending[0].State != "interrupted" {
		t.Fatal("expected interrupted")
	}
	if r2.pending[0].binding == nil || r2.pending[0].binding.Revision != v.Revision || r2.pending[0].binding.Provider != v.Provider {
		t.Fatal("binding not preserved")
	}
	pub, _ := json.Marshal(r2.pending)
	if strings.Contains(string(pub), v.Revision) {
		t.Fatal("revision leaked")
	}
}
