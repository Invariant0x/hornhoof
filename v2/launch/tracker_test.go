package main

import (
	"encoding/json"
	"fmt"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

const trackerPath = "/api/team/tracker"

func trackerProject(t *testing.T) (projectStore, *application) {
	t.Helper()
	d := testDisk(t)
	a := newApplication(d, "test")
	r := roomCall(a.local, "POST", "/api/company", `{"name":"Orbit","world":"cyberpunk","template":"startup"}`)
	if r.Code != 201 {
		t.Fatal(r.Code, r.Body.String())
	}
	return d, a
}

type boardReply struct {
	Version int
	Goals   []struct {
		ID, Parent, Title, Criterion, Result, Assignee string
		Accepted                                       bool
	}
	CanManage bool
}

func boardCall(t *testing.T, h http.Handler, method, body string, want int) boardReply {
	t.Helper()
	w := roomCall(h, method, trackerPath, body)
	if w.Code != want {
		t.Fatalf("%s %s: got %d, want %d: %s", method, body, w.Code, want, w.Body.String())
	}
	var b boardReply
	if want == 200 && json.Unmarshal(w.Body.Bytes(), &b) != nil {
		t.Fatal("invalid board")
	}
	return b
}
func TestSharedGoalTreeSurvivesRestartAndRejectsStaleWrites(t *testing.T) {
	d, a := trackerProject(t)
	b := boardCall(t, a.local, "GET", "", 200)
	if !b.CanManage || len(b.Goals) != 0 {
		t.Fatal(b)
	}
	b = boardCall(t, a.local, "POST", `{"action":"create","version":0,"title":"Open the studio","criterion":"The booking page accepts a reservation"}`, 200)
	id := b.Goals[0].ID
	b = boardCall(t, a.local, "POST", `{"action":"expand","version":1,"goal":"`+id+`","steps":[{"title":"Publish booking page","criterion":"Page is public"},{"title":"Test booking","criterion":"Receipt arrives"}]}`, 200)
	if len(b.Goals) != 3 || b.Goals[1].Parent != id {
		t.Fatal(b)
	}
	boardCall(t, a.local, "POST", `{"action":"expand","version":1,"goal":"`+id+`","steps":[{"title":"Duplicate","criterion":"Receipt"}]}`, 409)
	child := b.Goals[1].ID
	boardCall(t, a.local, "POST", `{"action":"accept","version":2,"goal":"`+child+`"}`, 409)
	boardCall(t, a.local, "POST", `{"action":"report","version":2,"goal":"`+child+`","result":"Booking page published and verified"}`, 200)
	b = boardCall(t, routes(d, "restart"), "POST", `{"action":"accept","version":3,"goal":"`+child+`"}`, 200)
	if !b.Goals[1].Accepted || b.Goals[0].ID != id || b.Version != 4 {
		t.Fatal(b)
	}
}
func TestFirstTrackerReadImportsWholeLegacyGoal(t *testing.T) {
	d, a := trackerProject(t)
	title := strings.Repeat("x", 4000)
	if err := d.WriteFile("goal.json", []byte(`{"goal":"`+title+`"}`)); err != nil {
		t.Fatal(err)
	}
	b := boardCall(t, a.local, "GET", "", 200)
	again := boardCall(t, routes(d, "next"), "GET", "", 200)
	if len(b.Goals) != 1 || b.Goals[0].Title != title || again.Goals[0].ID != b.Goals[0].ID {
		t.Fatal("legacy goal was lost or copied twice")
	}
}
func TestParticipantCannotChangeCompanyGoal(t *testing.T) {
	_, a := trackerProject(t)
	r := httptest.NewRequest("POST", "https://example.test"+trackerPath, strings.NewReader(`{"action":"create","version":0,"title":"Other goal"}`))
	r.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	a.team.teamRequest(w, r, person{ID: "member", Department: "operations"}, false)
	if w.Code != 403 {
		t.Fatal(w.Code)
	}
}

func TestTrackerReturnKeepsEvidenceAndNotifiesAssigneeOnce(t *testing.T) {
	d, a := trackerProject(t)
	b := boardCall(t, a.local, "POST", `{"action":"create","version":0,"title":"Ship the app","criterion":"The test passes"}`, 200)
	id := b.Goals[0].ID
	change := func(version int, action string, fields map[string]any, want int) {
		t.Helper()
		fields["version"] = version
		fields["goal"] = id
		fields["action"] = action
		raw, _ := json.Marshal(fields)
		boardCall(t, a.local, "POST", string(raw), want)
	}
	change(1, "assign", map[string]any{"assignee": "head-operations"}, 200)
	change(2, "report", map[string]any{"result": "First run"}, 200)
	change(3, "reopen", map[string]any{"feedback": "Attach the actual receipt"}, 200)
	read := roomCall(routes(d, "after"), "GET", trackerPath, "")
	if !strings.Contains(read.Body.String(), "First run") || !strings.Contains(read.Body.String(), "Attach the actual receipt") {
		t.Fatal("revision discarded evidence")
	}
	r := roomCall(a.local, "GET", "/api/agents/head-operations/inbox", "")
	var box struct{ Total int }
	json.Unmarshal(r.Body.Bytes(), &box)
	if box.Total != 2 {
		t.Fatal("expected one notice per round", box.Total)
	}
	boardCall(t, a.local, "GET", "", 200)
	again := roomCall(a.local, "GET", "/api/agents/head-operations/inbox", "")
	json.Unmarshal(again.Body.Bytes(), &box)
	if box.Total != 2 {
		t.Fatal("duplicate assignment")
	}
}

func TestPlannerParsesRealProviderEnvelopesAndAsksForClarification(t *testing.T) {
	for _, protocol := range []string{"openai", "anthropic"} {
		t.Run(protocol, func(t *testing.T) {
			upstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				var body map[string]any
				if json.NewDecoder(r.Body).Decode(&body) != nil || body["model"] != "test-model" {
					t.Error("wrong provider request")
				}
				reply := `{"question":"Which audience should the studio serve?"}`
				if protocol == "anthropic" {
					if body["system"] == nil {
						t.Error("missing planning skill")
					}
					json.NewEncoder(w).Encode(map[string]any{"content": []any{map[string]string{"type": "text", "text": reply}}})
				} else {
					msgs := body["messages"].([]any)
					if msgs[0].(map[string]any)["role"] != "system" {
						t.Error("missing planning skill")
					}
					json.NewEncoder(w).Encode(map[string]any{"choices": []any{map[string]any{"message": map[string]string{"content": reply}}}})
				}
			}))
			defer upstream.Close()
			m := modelConnection{BaseURL: upstream.URL, Model: "test-model", Protocol: protocol}
			p, status := runPlanner(t.Context(), m, upstream.Client(), "Open a studio")
			if status != 200 || p.Question == "" || len(p.Steps) != 0 {
				t.Fatalf("planner: %d %#v", status, p)
			}
		})
	}
}

func TestAgentReportsOnlyItsAssignmentAndRound(t *testing.T) {
	_, a := trackerProject(t)
	owner := teamAgent{ID: "orchestrator"}
	id, code := a.team.goalTool(owner, "company_goal", toolArgs{Title: "Launch", Criterion: "Booking works"})
	if code != 200 {
		t.Fatal(code)
	}
	goal := id.(string)
	agent := teamAgent{ID: "head-operations"}
	boardCall(t, a.local, "POST", `{"action":"assign","assignee":"head-operations","version":1,"goal":"`+goal+`"}`, 200)
	args := toolArgs{ID: goal, Round: "1", Text: "Receipt 16"}
	if _, s := a.team.goalTool(owner, "report_goal", args); s != 403 {
		t.Fatal("wrong agent", s)
	}
	for range 2 {
		if _, s := a.team.goalTool(agent, "report_goal", args); s != 200 {
			t.Fatal("same receipt", s)
		}
	}
	boardCall(t, a.local, "POST", `{"action":"reopen","version":3,"goal":"`+goal+`","feedback":"Check receipt date"}`, 200)
	if _, s := a.team.goalTool(agent, "report_goal", args); s != 409 {
		t.Fatal("stale round", s)
	}
	args.Round = "2"
	args.Text = "Checked receipt date"
	if _, s := a.team.goalTool(agent, "report_goal", args); s != 200 {
		t.Fatal(s)
	}
	boardCall(t, a.local, "POST", `{"action":"accept","version":5,"goal":"`+goal+`"}`, 200)
	if _, s := a.team.goalTool(agent, "company_goal", toolArgs{Title: "Change company"}); s != 403 {
		t.Fatal("changed goal", s)
	}
}

func TestMailGrantCannotSetCompanyGoal(t *testing.T) {
	_, a := trackerProject(t)
	body := `{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"company_goal","arguments":{"title":"Unexpected","criterion":"Wrong scope"}}}`
	request := func(scope, grant string) *httptest.ResponseRecorder {
		r := httptest.NewRequest("POST", "http://localhost/internal/agent-"+scope+"/orchestrator", strings.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+plan.Grant("test", grant+"/orchestrator"))
		w := httptest.NewRecorder()
		a.local.ServeHTTP(w, r)
		return w
	}
	request("mail", "mail")
	b := boardCall(t, a.local, "GET", "", 200)
	if len(b.Goals) > 0 {
		t.Fatal("mail credential created a tracker record")
	}
	if r := request("tracker", "mail"); r.Code != 403 {
		t.Fatal("wrong grant", r.Code)
	}
	if r := request("tracker", "tracker"); r.Code != 200 {
		t.Fatal("tracker grant", r.Code)
	}
	if b := boardCall(t, a.local, "GET", "", 200); len(b.Goals) != 1 {
		t.Fatal("missing authorized goal")
	}
}

func TestOrchestratorShowsTheCanonicalGoalAfterReload(t *testing.T) {
	d, a := trackerProject(t)
	b := boardCall(t, a.local, "POST", `{"action":"create","version":0,"title":"Open a studio"}`, 200)
	r := roomCall(routes(d, "next"), "GET", "/api/orchestrator", "")
	var v struct{ CompanyGoal struct{ ID, Title string } }
	if json.Unmarshal(r.Body.Bytes(), &v) != nil || v.CompanyGoal.ID != b.Goals[0].ID || v.CompanyGoal.Title != "Open a studio" {
		t.Fatal("conversation lost its tracker goal")
	}
}

func TestOrchestratorReadsCurrentPlanWithoutCreatingAnotherGoal(t *testing.T) {
	_, a := trackerProject(t)
	b := boardCall(t, a.local, "POST", `{"action":"create","version":0,"title":"Open bookings","criterion":"Receipt issued"}`, 200)
	value, status := a.team.goalTool(teamAgent{ID: "orchestrator"}, "company_plan", toolArgs{})
	data, _ := json.Marshal(value)
	if status != 200 || !strings.Contains(string(data), b.Goals[0].ID) {
		t.Fatal(status, string(data))
	}
	if _, s := a.team.goalTool(teamAgent{ID: "head-operations"}, "company_plan", toolArgs{}); s != 403 {
		t.Fatal("unexpected access", s)
	}
}

func TestInvalidSavedGoalHierarchyFailsClosed(t *testing.T) {
	d, a := trackerProject(t)
	bad := `{"version":1,"goals":[{"id":"a","parent":"a","title":"cycle"}]}`
	if err := d.WriteFile("tracker.json", []byte(bad)); err != nil {
		t.Fatal(err)
	}
	boardCall(t, a.local, "GET", "", 500)
	stored, _ := d.ReadFile("tracker.json")
	if string(stored) != bad {
		t.Fatal("overwrote corrupt data")
	}
}

func TestEightIndependentOutcomesHaveEightDirectNoticesAndNoUpwardMail(t *testing.T) {
	_, app := trackerProject(t)
	b := boardCall(t, app.local, "POST", `{"action":"create","version":0,"title":"Prepare the release","criterion":"Eight receipts"}`, 200)
	steps := make([]map[string]string, 8)
	for i := range steps {
		steps[i] = map[string]string{"title": fmt.Sprintf("Outcome %d", i+1), "criterion": "A verifiable receipt"}
	}
	update := func(action, id string, fields map[string]any) {
		t.Helper()
		fields["action"] = action
		fields["goal"] = id
		fields["version"] = b.Version
		raw, _ := json.Marshal(fields)
		b = boardCall(t, app.local, "POST", string(raw), 200)
	}
	update("expand", b.Goals[0].ID, map[string]any{"steps": steps})
	worker := teamAgent{ID: "head-operations"}
	var ids []string
	for _, g := range b.Goals[1:] {
		ids = append(ids, g.ID)
		update("assign", g.ID, map[string]any{"assignee": worker.ID})
	}
	box := app.team.room(worker).mail
	letters, s := box.pull()
	if s != 200 || len(letters) != 8 {
		t.Fatalf("batch %d, %d", s, len(letters))
	}
	var receipts []string
	for _, l := range letters {
		receipts = append(receipts, l.ID)
	}
	if _, s := app.team.callMail(worker, directory{}, "read", toolArgs{IDs: receipts}); s != 200 {
		t.Fatal(s)
	}
	for _, id := range ids {
		args := toolArgs{ID: id, Round: "1", Text: "Recorded evidence"}
		for range 2 {
			if _, s := app.team.goalTool(worker, "report_goal", args); s != 200 {
				t.Fatal(s)
			}
		}
		b = boardCall(t, app.local, "GET", "", 200)
		update("accept", id, map[string]any{})
	}
	p, _ := box.page("", 16)
	orch, _ := app.team.room(teamAgent{ID: "orchestrator"}).mail.page("", 16)
	if p.Total != 8 || p.UnreadCount != 0 || orch.Total != 0 {
		t.Fatal("unexpected coordination traffic", p.Total, p.UnreadCount, orch.Total)
	}
}

func TestCompletedWorkDoesNotGenerateALateAssignment(t *testing.T) {
	_, app := trackerProject(t)
	c := app.team
	cs, _ := readState(c.disk)
	d, _ := c.access.directory(cs.Company)
	worker, _ := d.agent("head-operations")
	v := 0
	b, e := c.goals.Apply(tracker.Change{Action: "create", Version: &v, Step: tracker.Step{Title: "Release", Criterion: "Receipt"}}, "")
	if e != nil {
		t.Fatal(e)
	}
	id := b.Goals[0].ID
	for _, ch := range []tracker.Change{{Action: "assign", Assignee: worker.ID}, {Action: "report", Result: "Receipt confirmed"}, {Action: "accept"}} {
		ch.Version = &b.Version
		ch.Goal = id
		b, e = c.goals.Apply(ch, "")
		if e != nil {
			t.Fatal(e)
		}
	}
	if _, status := c.callMail(worker, d, "inbox", toolArgs{}); status != 200 {
		t.Fatal(status)
	}
	page, _ := c.room(worker).mail.page("", 16)
	if page.Total != 0 {
		t.Fatal("sent obsolete work", page.Total)
	}
}
