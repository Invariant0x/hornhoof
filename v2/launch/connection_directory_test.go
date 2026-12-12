package main

import (
	"encoding/json"
	"fmt"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func TestConnectionDirectory(t *testing.T) {
	d, a := trackerProject(t)
	t.Setenv("HORNHOOF_MANAGER_HOST", "qa-host")
	a.team.models.set("local_model", modelConnection{Model: "fixture", Key: "secret-fixture"})
	put := roomCall(a.local, "PUT", "/api/agents/orchestrator/connection", `{"provider":"local_model"}`)
	if put.Code != 204 {
		t.Fatalf("PUT connection: got %d, want 204", put.Code)
	}

	b := newApplication(d, "restart")

	get := roomCall(b.local, "GET", "/api/team/connections", "")
	if get.Code != 200 {
		t.Fatalf("GET connections: got %d, want 200", get.Code)
	}

	var resp struct {
		Host        string                 `json:"host"`
		Assignments map[string][]teamAgent `json:"assignments"`
	}
	if err := json.Unmarshal(get.Body.Bytes(), &resp); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if resp.Host != "qa-host" {
		t.Fatalf("host: got %q, want qa-host", resp.Host)
	}
	agents, ok := resp.Assignments["local_model"]
	if !ok || len(agents) != 1 || agents[0].ID != "orchestrator" {
		t.Fatalf("assignments: got %v", resp.Assignments)
	}
	if strings.Contains(get.Body.String(), "secret-fixture") {
		t.Fatal("secret leaked in response")
	}

	r := httptest.NewRequest("GET", "/api/team/connections", nil)
	w := httptest.NewRecorder()
	b.team.teamRequest(w, r, person{Owner: true}, false)
	if w.Code != 403 {
		t.Fatalf("remote owner: got %d, want 403", w.Code)
	}
}

func TestProfileUsageAfterWrite(t *testing.T) {
	d, a := trackerProject(t)
	now := time.UnixMilli(5000000000)
	data := func(n int) []byte {
		return []byte(fmt.Sprintf(`{"messages":[{"info":{"role":"assistant","id":"m","time":{"completed":%d},"tokens":{"total":%d}}}]}`, now.UnixMilli(), n))
	}
	if err := d.WriteFile(archiveName("head-dev-local_model"), data(10)); err != nil {
		t.Fatal(err)
	}
	usage := a.team.connectionUsage(now)
	if usage["local_model"].Tokens != 10 {
		t.Fatalf("sum: got %d, want 10", usage["local_model"].Tokens)
	}
	if err := a.team.rooms["orchestrator"].sessions.archives.Write("local_model", data(20)); err != nil {
		t.Fatal(err)
	}
	usage = a.team.connectionUsage(now)
	if usage["local_model"].Tokens != 30 {
		t.Fatalf("sum: got %d, want 30", usage["local_model"].Tokens)
	}
	usage = a.team.connectionUsage(now)
	if usage["local_model"].Tokens != 30 {
		t.Fatalf("sum: got %d, want 30", usage["local_model"].Tokens)
	}
	if err := a.team.rooms["orchestrator"].sessions.archives.Write("local_model", data(40)); err != nil {
		t.Fatal(err)
	}
	usage = a.team.connectionUsage(now)
	if usage["local_model"].Tokens != 50 {
		t.Fatalf("sum: got %d, want 50", usage["local_model"].Tokens)
	}
	if len(a.team.rooms) != 1 {
		t.Fatalf("rooms: got %d, want 1", len(a.team.rooms))
	}
}

func TestDeniedAssignmentLeavesRoomsUnchanged(t *testing.T) {
	_, a := trackerProject(t)
	path := "/api/agents/head-operations/connection"
	owner := person{ID: "owner", Name: "Owner", Owner: true}
	before := len(a.team.rooms)

	r := httptest.NewRequest("PUT", path, strings.NewReader(`{"provider":"local_model"}`))
	r.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	a.team.teamRequest(w, r, owner, false)
	if w.Code != 403 {
		t.Fatalf("remote owner PUT: got %d, want 403", w.Code)
	}
	if len(a.team.rooms) != before {
		t.Fatalf("rooms after remote PUT: got %d, want %d", len(a.team.rooms), before)
	}

	r2 := httptest.NewRequest("GET", path, nil)
	w2 := httptest.NewRecorder()
	a.team.teamRequest(w2, r2, owner, true)
	if w2.Code != 405 {
		t.Fatalf("local owner GET: got %d, want 405", w2.Code)
	}
	if len(a.team.rooms) != before {
		t.Fatalf("rooms after local GET: got %d, want %d", len(a.team.rooms), before)
	}
}
