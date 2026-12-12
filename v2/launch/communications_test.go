package main

import (
	"encoding/json"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func TestAddressedMailHasItsOwnRecipientAndReadReceipt(t *testing.T) {
	disk := testDisk(t)
	h := routes(disk, "boot")
	roomCall(h, "POST", "/api/company", `{"name":"Orbit","world":"cyberpunk","template":"startup"}`)
	offer := roomCall(h, "POST", "/api/agents/orchestrator/inbox", `{"id":"letter_one","text":"Review the launch."}`)
	if offer.Code != 201 {
		t.Fatalf("mail creation: %d", offer.Code)
	}
	var page struct {
		UnreadCount int
		Letters     []struct {
			ID, Text string
			Unread   bool
		}
	}
	r := roomCall(routes(disk, "next"), "GET", "/api/agents/orchestrator/inbox", "")
	if r.Code != 200 || json.Unmarshal(r.Body.Bytes(), &page) != nil || page.UnreadCount != 1 || len(page.Letters) != 1 || page.Letters[0].Text != "Review the launch." {
		t.Fatal("addressed letter not restored")
	}
	if r := roomCall(h, "POST", "/api/agents/orchestrator/inbox/read", `{"all":true}`); r.Code != 200 {
		t.Fatal(r.Code)
	}
	if r := roomCall(h, "POST", "/api/agents/orchestrator/inbox", `{"id":"letter_one","text":"Review the launch."}`); r.Code != 200 {
		t.Fatal("redelivery was not idempotent", r.Code)
	}
	r = roomCall(h, "GET", "/api/agents/orchestrator/inbox", "")
	json.Unmarshal(r.Body.Bytes(), &page)
	if page.UnreadCount != 0 || len(page.Letters) != 1 {
		t.Fatal("read state changed")
	}
}
func TestSharingRequiresOwnerCredentialsAndDoesNotExposeManagement(t *testing.T) {
	h := routes(testDisk(t), "boot")
	roomCall(h, "POST", "/api/company", `{"name":"Orbit","world":"cyberpunk","template":"startup"}`)
	res := roomCall(h, "POST", "/api/company/access", `{"name":"orbit"}`)
	if res.Code != 400 {
		t.Fatalf("invalid owner setup %d", res.Code)
	}
	for _, path := range []string{"/api/company", "/api/plans", "/api/orchestrator/terminal"} {
		req := httptest.NewRequest(http.MethodGet, "https://orbit.hornhoof.org"+path, strings.NewReader(""))
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		if w.Code == 200 || w.Code == 101 {
			t.Fatal("unexpected access", path)
		}
	}
}

type accessStore struct {
	projectStore
	writes int
	fail   bool
}

func (d *accessStore) WriteFile(file string, b []byte) error {
	if file == "company-access.json" {
		d.writes++
		if d.fail {
			return io.ErrShortWrite
		}
	}
	return d.projectStore.WriteFile(file, b)
}

func acceptAfterRetry(t *testing.T, access *teamAccess, disk *accessStore, accept func() *httptest.ResponseRecorder) *http.Cookie {
	t.Helper()
	access.window, access.attempts = time.Now(), 60
	limited := accept()
	if limited.Code != 429 || len(limited.Result().Cookies()) != 0 {
		t.Fatal("sign-in budget must apply before creating the account", limited.Code)
	}
	records, err := access.read()
	if err != nil || len(records.Invites) != 1 || len(records.Accounts) != 1 || len(records.Sessions) != 0 {
		t.Fatal("limited request consumed the invitation or created an account")
	}
	access.window = time.Now().Add(-2 * time.Minute)
	disk.fail = true
	failed := accept()
	if failed.Code != 507 || len(failed.Result().Cookies()) != 0 {
		t.Fatal("storage failure must not issue a session", failed.Code)
	}
	disk.fail, disk.writes = false, 0
	accepted := accept()
	if accepted.Code != 204 || len(accepted.Result().Cookies()) != 1 {
		t.Fatal(accepted.Code)
	}
	if disk.writes != 1 {
		t.Fatal("membership and session must commit together", disk.writes)
	}
	return accepted.Result().Cookies()[0]
}

func TestGuestSessionFollowsInvitedDepartmentAndStopsOnLogout(t *testing.T) {
	disk := &accessStore{projectStore: testDisk(t)}
	app := newApplication(disk, "boot")
	roomCall(app.local, "POST", "/api/company", `{"name":"Orbit","world":"cyberpunk","template":"startup"}`)
	if app.team.access.owner("owner@example.test", "test-password-123", "Owner") != 201 {
		t.Fatal("owner setup")
	}
	actual, _ := readState(app.team.disk)
	directory, _ := app.team.access.directory(actual.Company)
	department := directory.Departments[0].ID
	code, status := app.team.access.invite("member@example.test", department, true)
	if status != 201 {
		t.Fatal(status)
	}
	guest := app.team.public("orbit.hornhoof.org")
	origin := "https://orbit.hornhoof.org"
	var cookie *http.Cookie
	call := func(method, path, originHeader string, body map[string]string) *httptest.ResponseRecorder {
		data, _ := json.Marshal(body)
		r := httptest.NewRequest(method, origin+path, strings.NewReader(string(data)))
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("Origin", originHeader)
		if cookie != nil {
			r.AddCookie(cookie)
		}
		w := httptest.NewRecorder()
		guest.ServeHTTP(w, r)
		return w
	}
	creds := map[string]string{"token": code, "email": "another@example.test", "password": "member-password-123", "name": "Pilot"}
	if got := call("POST", "/auth/accept", origin, creds).Code; got != 403 {
		t.Fatal("wrong invite identity", got)
	}
	creds["email"] = "member@example.test"
	if got := call("POST", "/auth/accept", "https://other.example", creds).Code; got != 403 {
		t.Fatal("unexpected origin", got)
	}
	cookie = acceptAfterRetry(t, &app.team.access, disk, func() *httptest.ResponseRecorder {
		return call("POST", "/auth/accept", origin, creds)
	})
	if !cookie.Secure || !cookie.HttpOnly || cookie.SameSite != http.SameSiteStrictMode || cookie.Path != "/" {
		t.Fatal("cookie scope")
	}
	if call("POST", "/auth/accept", origin, creds).Code != 403 {
		t.Fatal("invitation used twice")
	}
	for _, path := range []string{"/api/orchestrator", "/api/agents/orchestrator/conversation", "/api/agents/orchestrator/inbox", "/api/plans", "/internal/model/local_model", "/api/agents/head-" + department + "/terminal"} {
		if got := call("GET", path, origin, nil).Code; got != 403 {
			t.Error(path, got)
		}
	}
	if got := call("POST", "/api/agents/orchestrator/inbox", origin, map[string]string{"id": "wrong", "text": "outside department"}).Code; got != 403 {
		t.Fatal(got)
	}
	for _, path := range []string{"/api/team", "/api/company", "/api/agents/head-" + department + "/conversation", "/api/agents/head-" + department + "/inbox"} {
		if got := call("GET", path, origin, nil).Code; got != 200 {
			t.Error(path, got)
		}
	}
	if call("POST", "/auth/logout", origin, nil).Code != 204 || call("GET", "/api/team", origin, nil).Code != 401 {
		t.Fatal("session survived logout")
	}
	cookie = nil
	delete(creds, "token")
	if w := call("POST", "/auth/accept", origin, creds); w.Code != 403 || len(w.Result().Cookies()) != 0 {
		t.Fatal("an empty invitation must not sign in an existing user", w.Code)
	}
	password := creds["password"]
	creds["password"] = "wrong-test-password"
	if w := call("POST", "/auth/login", origin, creds); w.Code != 401 || len(w.Result().Cookies()) != 0 {
		t.Fatal("login did not reject the wrong password", w.Code)
	}
	creds["password"] = password
	signedIn := call("POST", "/auth/login", origin, creds)
	if signedIn.Code != 204 || len(signedIn.Result().Cookies()) != 1 {
		t.Fatal("the new member could not sign back in", signedIn.Code)
	}
	cookie = signedIn.Result().Cookies()[0]
	if call("GET", "/api/agents/head-"+department+"/conversation", origin, nil).Code != 200 {
		t.Fatal("membership did not survive a new session")
	}
	r := httptest.NewRequest("GET", "http://localhost/api/team", nil)
	r.Header.Set("X-Forwarded-Host", "orbit.hornhoof.org")
	w := httptest.NewRecorder()
	guest.ServeHTTP(w, r)
	if w.Code != 403 {
		t.Fatal("unexpected host")
	}
}

func TestAgentMailGrantCannotReadAnotherAgent(t *testing.T) {
	app := newApplication(testDisk(t), "boot")
	roomCall(app.local, "POST", "/api/company", `{"name":"Orbit","world":"cyberpunk","template":"startup"}`)
	state, _ := readState(app.team.disk)
	d, _ := app.team.access.directory(state.Company)
	head := d.Agents[1].ID
	call := func(target, sender, method, args string) (int, string) {
		body := `{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"` + method + `","arguments":` + args + `}}`
		r := httptest.NewRequest("POST", "http://localhost/internal/agent-mail/"+target, strings.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+plan.Grant("boot", "mail/"+sender))
		w := httptest.NewRecorder()
		app.local.ServeHTTP(w, r)
		return w.Code, w.Body.String()
	}
	if s, _ := call(head, "orchestrator", "inbox", "{}"); s != 403 {
		t.Fatal("scope", s)
	}
	if s, body := call("orchestrator", "orchestrator", "send", `{"to":"`+head+`","id":"dispatch","text":"Review the launch"}`); s != 200 || strings.Contains(body, `"isError":true`) {
		t.Fatal("send", s, body)
	}
	if _, body := call("orchestrator", "orchestrator", "inbox", "{}"); strings.Contains(body, "Review the launch") {
		t.Fatal("wrong recipient")
	}
	if _, body := call(head, head, "inbox", "{}"); !strings.Contains(body, "Review the launch") {
		t.Fatal("lost delivery")
	}
}

func TestPersonalAgentBelongsToItsCreatorEvenWithinOneDepartment(t *testing.T) {
	app := newApplication(testDisk(t), "boot")
	roomCall(app.local, "POST", "/api/company", `{"name":"Orbit","world":"cyberpunk","template":"startup"}`)
	first := person{ID: "first", Name: "First", Department: "operations"}
	second := person{ID: "second", Name: "Second", Department: "operations"}
	call := func(who person, method, path, body string) *httptest.ResponseRecorder {
		r := httptest.NewRequest(method, "https://orbit.hornhoof.org"+path, strings.NewReader(body))
		r.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		app.team.teamRequest(w, r, who, false)
		return w
	}
	created := call(first, "POST", "/api/team/agents", `{"name":"My editor"}`)
	var a teamAgent
	if created.Code != 201 || json.Unmarshal(created.Body.Bytes(), &a) != nil || a.ID == "" {
		t.Fatal("create personal agent", created.Code)
	}
	for _, p := range []person{first, second, {ID: "owner", Owner: true}} {
		visible := p.ID == first.ID
		if strings.Contains(call(p, "GET", "/api/team", "").Body.String(), a.ID) != visible {
			t.Fatal("directory privacy", p.ID)
		}
		got := call(p, "GET", "/api/agents/"+a.ID+"/conversation", "").Code
		if (visible && got != 200) || (!visible && got != 403) {
			t.Fatal("conversation privacy", p.ID, got)
		}
	}
}

func TestAgentCanAcknowledgeAWholeBatchWithoutSendingReplyLetters(t *testing.T) {
	_, a := trackerProject(t)
	c := a.team
	agent := teamAgent{ID: "head-operations"}
	box := c.room(agent).mail
	for _, text := range []string{"first", "second"} {
		if _, s := box.send(text, text, mailParty{Kind: "person", ID: "owner"}); s != 201 {
			t.Fatal(s)
		}
	}
	letters, _ := box.pull()
	ids := []string{letters[0].ID, letters[1].ID}
	args := map[string]any{"name": "read", "arguments": map[string]any{"ids": ids}}
	body, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": args})
	for range 2 {
		r := httptest.NewRequest("POST", "http://localhost/internal/agent-mail/"+agent.ID, strings.NewReader(string(body)))
		// The project's grant binds this tool call to its recipient.
		r.Header.Set("Authorization", "Bearer "+plan.Grant(c.proof, "mail/"+agent.ID))
		w := httptest.NewRecorder()
		a.local.ServeHTTP(w, r)
		if w.Code != 200 || !strings.Contains(w.Body.String(), `"isError":false`) {
			t.Fatal("batch receipt", w.Code, w.Body.String())
		}
	}
	if remaining, _ := box.pull(); len(remaining) != 0 {
		t.Fatal("batch acknowledged only partly")
	}
	p, _ := c.room(teamAgent{ID: "orchestrator"}).mail.page("", 1)
	if p.Total != 0 {
		t.Fatal("receipt created upward mail")
	}
}

func TestMailboxPullRetriesOnlyItsOwnAssignments(t *testing.T) {
	_, a := trackerProject(t)
	c := a.team
	company, _ := readState(c.disk)
	d, _ := c.access.directory(company.Company)
	version := 0
	b, e := c.goals.Apply(tracker.Change{Action: "create", Version: &version, Step: tracker.Step{Title: "Launch", Criterion: "Booked"}}, "")
	if e != nil {
		t.Fatal(e)
	}
	b, e = c.goals.Apply(tracker.Change{Action: "assign", Goal: b.Goals[0].ID, Version: &b.Version, Assignee: "head-operations"}, "")
	if e != nil {
		t.Fatal(e)
	}
	orch, _ := d.agent("orchestrator")
	ops, _ := d.agent("head-operations")
	c.callMail(orch, d, "inbox", toolArgs{})
	page, _ := c.room(ops).mail.page("", 1)
	if page.Total != 0 {
		t.Fatal("one agent's poll delivered another agent's pending work")
	}
	c.callMail(ops, d, "inbox", toolArgs{})
	page, _ = c.room(ops).mail.page("", 1)
	if page.Total != 1 {
		t.Fatal("offline assignment lost")
	}
}
