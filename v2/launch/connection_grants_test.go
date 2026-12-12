package main

import (
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"net/http/httptest"
	"strings"
	"testing"
)

func setupTestAccounts(t *testing.T, a *application, accounts map[string]account) {
	t.Helper()
	access := &a.team.access
	people, err := access.read()
	if err != nil {
		t.Fatal(err)
	}
	for k, v := range accounts {
		people.Accounts[k] = v
	}
	if err = access.save(people); err != nil {
		t.Fatal(err)
	}
}

func TestConnectionAudience(t *testing.T) {
	d, a := trackerProject(t)
	access := &a.team.access
	setupTestAccounts(t, a, map[string]account{
		"owner@a.test":  {Person: person{ID: "owner", Department: "operations", Name: "Owner"}},
		"member@a.test": {Person: person{ID: "member", Department: "operations", Name: "Member"}},
		"other@a.test":  {Person: person{ID: "other", Department: "design", Name: "Other"}},
	})
	const id = "local_model"
	dir := directory{Departments: []department{{"operations", "Operations"}, {"design", "Design"}}}
	data := append([]byte{plan.EnvelopeVersion}, make([]byte, 64)...)
	if err := d.WriteFile(plan.ProfileFile(id), data); err != nil {
		t.Fatal(err)
	}
	a.team.models.set(id, modelConnection{Model: "example"})

	if !access.canUseConnection("owner", id) {
		t.Fatal("owner should have default access")
	}
	if access.canUseConnection("member", id) {
		t.Fatal("member should not have access by default")
	}
	if access.canUseConnection("other", id) {
		t.Fatal("other should not have access by default")
	}

	if code := access.setConnectionAudience(id, connectionAudience{Mode: "departments", Departments: []string{"operations"}}, dir); code != 204 {
		t.Fatal("grant to operations failed", code)
	}
	if !access.canUseConnection("member", id) {
		t.Fatal("member should have access after operations grant")
	}
	if access.canUseConnection("other", id) {
		t.Fatal("other should not have access after operations-only grant")
	}

	agent := teamAgent{ID: "head-design", Department: "design"}
	a.team.room(agent)
	path := "/api/agents/head-design/conversation"
	body := `{"id":"msg_deny","provider":"local_model","text":"test","requestedBy":"other"}`
	r := httptest.NewRequest("POST", path, strings.NewReader(body))
	r.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	a.team.teamRequest(w, r, person{ID: "other", Department: "design", Name: "Other"}, false)
	if w.Code != 403 {
		t.Fatal("expected 403 for denied member", w.Code)
	}

	if code := access.setConnectionAudience(id, connectionAudience{Mode: "company"}, dir); code != 204 {
		t.Fatal("grant to company failed", code)
	}
	if !access.canUseConnection("other", id) {
		t.Fatal("other should have access after company grant")
	}
	if !access.canUseConnection("member", id) {
		t.Fatal("member should still have access after company grant")
	}

	if code := access.setConnectionAudience(id, connectionAudience{Mode: "owner"}, dir); code != 204 {
		t.Fatal("revoke failed", code)
	}
	if access.canUseConnection("member", id) {
		t.Fatal("member should not have access after revoke")
	}
	if access.canUseConnection("other", id) {
		t.Fatal("other should not have access after revoke")
	}

	b := newApplication(d, "restart")
	if b.team.access.canUseConnection("member", id) {
		t.Fatal("member should not have access after restart revoke")
	}
	if b.team.access.canUseConnection("other", id) {
		t.Fatal("other should not have access after restart revoke")
	}
	if !b.team.access.canUseConnection("owner", id) {
		t.Fatal("owner should retain access after restart")
	}
}

func TestConnectionRevocation(t *testing.T) {
	d, a := trackerProject(t)
	access := &a.team.access
	setupTestAccounts(t, a, map[string]account{
		"owner@a.test":  {Person: person{ID: "owner", Department: "operations", Name: "Owner"}},
		"member@a.test": {Person: person{ID: "member", Department: "operations", Name: "Member"}},
	})
	const id = "local_model"
	dir := directory{Departments: []department{{"operations", "Operations"}}}
	data := append([]byte{plan.EnvelopeVersion}, make([]byte, 64)...)
	if err := d.WriteFile(plan.ProfileFile(id), data); err != nil {
		t.Fatal(err)
	}
	a.team.models.set(id, modelConnection{Model: "example"})

	if code := access.setConnectionAudience(id, connectionAudience{Mode: "departments", Departments: []string{"operations"}}, dir); code != 204 {
		t.Fatal("grant failed", code)
	}

	a.team.binary.path = "/missing-hornhoof-client"
	room := a.team.room(teamAgent{ID: "head-operations", Department: "operations"})
	room.loaded = true
	room.busy = true
	room.pending = append(room.pending, agentTurn{
		agentInput:  agentInput{ID: "msg_revoked", Provider: id, Text: "test"},
		State:       "queued",
		RequestedBy: "member",
	})

	if code := access.setConnectionAudience(id, connectionAudience{Mode: "owner"}, dir); code != 204 {
		t.Fatal("revoke failed", code)
	}

	room.deliver()

	if len(room.pending) != 1 {
		t.Fatalf("expected 1 pending turn, got %d", len(room.pending))
	}
	if room.pending[0].State != "interrupted" {
		t.Fatalf("expected interrupted state, got %s", room.pending[0].State)
	}

	if current, _ := d.ReadFile(plan.ProfileFile(id)); len(current) == 0 {
		t.Fatal("grant check should not write a credential")
	}
}
