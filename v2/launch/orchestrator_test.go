package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func roomCall(h http.Handler, method, path, body string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, "http://localhost:8123"+path, strings.NewReader(body))
	r.Header.Set("Origin", "http://localhost:8123")
	r.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	return w
}
func TestFirstOrchestratorOpensTheConversationOnce(t *testing.T) {
	disk := testDisk(t)
	h := routes(disk, "boot")
	if r := roomCall(h, "GET", "/api/orchestrator", ""); r.Code != 409 {
		t.Fatalf("before company: %d", r.Code)
	}
	if _, err := createCompany(disk, companySetup{Name: "Nile", startingScene: startingScene{World: "egypt"}}); err != nil {
		t.Fatal(err)
	}
	var first string
	for _, router := range []http.Handler{h, h, routes(disk, "next-boot")} {
		w := roomCall(router, "GET", "/api/orchestrator", "")
		var state struct {
			Welcome struct{ ID, Author string }
			Turns   []json.RawMessage
		}
		if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &state) != nil || state.Welcome.Author != "orchestrator" || state.Welcome.ID == "" || len(state.Turns) != 0 {
			t.Fatalf("missing opening message: %d", w.Code)
		}
		if first != "" && state.Welcome.ID != first {
			t.Fatal("replayed greeting")
		}
		first = state.Welcome.ID
	}
}

func TestInboxRequiresAnAvailableModel(t *testing.T) {
	disk := testDisk(t)
	if _, err := createCompany(disk, companySetup{Name: "Orchard", startingScene: startingScene{World: "cyberpunk"}}); err != nil {
		t.Fatal(err)
	}
	h := routes(disk, "boot")
	if got := roomCall(h, "POST", "/api/orchestrator", `{"id":"msg_one","text":"hello","provider":"local_model"}`); got.Code != 409 {
		t.Fatalf("without model: %d", got.Code)
	}
}

func TestInboxRetryRestartAndConcurrentOpen(t *testing.T) {
	disk := testDisk(t)
	c, err := createCompany(disk, companySetup{Name: "Orchard", startingScene: startingScene{World: "cyberpunk"}})
	if err != nil {
		t.Fatal(err)
	}
	// The running request could have reached the model before the process stopped.
	in := agentInput{ID: "msg_once", Text: "first", Provider: "local_model"}
	stored := []agentTurn{{agentInput: in, State: "running"}, {agentInput: agentInput{ID: "earlier", Text: "hi", Provider: "custom_api"}, Reply: "hello", State: "done"}}
	raw, _ := json.Marshal(stored)
	if err := disk.WriteFile(transcript, raw); err != nil {
		t.Fatal(err)
	}
	h := routes(disk, "restart")
	var view roomView
	r := roomCall(h, "GET", "/api/orchestrator", "")
	if err := json.Unmarshal(r.Body.Bytes(), &view); err != nil || view.Welcome.ID != c.ID+"/welcome" || len(view.Turns) != 2 || view.Turns[0].State != "interrupted" || view.Turns[1].Reply != "hello" {
		t.Fatal("restart lost acknowledged history or retried an uncertain delivery")
	}
	msg, _ := json.Marshal(in)
	for i := 0; i < 6; i++ {
		t.Run("concurrent duplicate", func(t *testing.T) {
			t.Parallel()
			if got := roomCall(h, "POST", "/api/orchestrator", string(msg)); got.Code != 200 {
				t.Fatal(got.Code)
			}
		})
	}
	if got := roomCall(h, "POST", "/api/orchestrator", `{"id":"msg_once","provider":"local_model","text":"changed"}`); got.Code != 409 {
		t.Fatal("reused id changed a message", got.Code)
	}
}
func TestTerminalRejectsExternalOrigins(t *testing.T) {
	disk := testDisk(t)
	createCompany(disk, companySetup{Name: "Nile", startingScene: startingScene{World: "egypt"}})
	req := httptest.NewRequest("GET", "http://localhost:8123/api/orchestrator/terminal", nil)
	req.Header.Set("Origin", "https://unrelated.example")
	w := httptest.NewRecorder()
	routes(disk, "boot").ServeHTTP(w, req)
	if w.Code != 403 {
		t.Fatal(w.Code)
	}
}

func TestTerminalAndChatReadTheProviderSessionAfterRestart(t *testing.T) {
	store := testDisk(t)
	if _, err := createCompany(store, companySetup{Name: "Atlas", startingScene: startingScene{World: "egypt"}}); err != nil {
		t.Fatal(err)
	}
	// This native message was submitted in the provider TUI, outside the web composer.
	raw := []byte(`{"info":{"id":"ses_native"},"messages":[{"info":{"role":"user","id":"msg_native","time":{"created":15}},"parts":[{"type":"text","text":"What comes first?"}]},{"info":{"role":"assistant","parentID":"msg_native","time":{"completed":20}},"parts":[{"type":"text","text":"Choose a goal."}]}]}`)
	if err := store.WriteFile("session-custom_api.json", raw); err != nil {
		t.Fatal(err)
	}
	for _, boot := range []string{"first", "next"} {
		res := roomCall(routes(store, boot), "GET", "/api/orchestrator", "")
		var view roomView
		if res.Code != 200 || json.Unmarshal(res.Body.Bytes(), &view) != nil || len(view.Turns) != 1 || view.Turns[0].Reply != "Choose a goal." || view.Turns[0].State != "done" {
			t.Fatal("the native session did not reopen")
		}
	}
}

func TestCompletedProviderErrorKeepsPartialReplyAndFailure(t *testing.T) {
	raw := []byte(`{"messages":[{"info":{"role":"user","id":"msg_one"},"parts":[{"type":"text","text":"Hello"}]},{"info":{"role":"assistant","parentID":"msg_one","time":{"completed":20},"error":{"name":"APIError"}},"parts":[{"type":"text","text":"Part of a reply"}]}]}`)
	turns, err := archiveTurns(raw, "custom_api")
	if err != nil || len(turns) != 1 || turns[0].State != "failed" || turns[0].Reply != "Part of a reply" {
		t.Fatalf("native failure lost: %+v, %v", turns, err)
	}
}

type archiveReadCounter struct {
	projectStore
	reads int
}

func (s *archiveReadCounter) ReadFile(name string) ([]byte, error) {
	if strings.HasPrefix(name, "session-") {
		s.reads++
	}
	return s.projectStore.ReadFile(name)
}

func TestPollingAnUnchangedConversationDoesNotRereadSessionFiles(t *testing.T) {
	store := &archiveReadCounter{projectStore: testDisk(t)}
	if _, err := createCompany(store, companySetup{Name: "Atlas", startingScene: startingScene{World: "cyberpunk"}}); err != nil {
		t.Fatal(err)
	}
	h := routes(store, "boot")
	if r := roomCall(h, "GET", "/api/orchestrator", ""); r.Code != 200 {
		t.Fatal(r.Code)
	}
	reads := store.reads
	if r := roomCall(h, "GET", "/api/orchestrator", ""); r.Code != 200 {
		t.Fatal(r.Code)
	}
	if store.reads != reads {
		t.Fatalf("one idle poll reopened %d native archives", store.reads-reads)
	}
}

func TestTerminalCheckpointReplacesOnlyItsOwnCachedHistory(t *testing.T) {
	store := &archiveReadCounter{projectStore: testDisk(t)}
	archives := sessionArchives{store: store, rows: make(map[string][]agentTurn)}
	for _, id := range []string{"local_model", "custom_api"} {
		if rows, err := archives.history(id); err != nil || len(rows) != 0 {
			t.Fatal("unexpected initial history", err)
		}
	}
	const entry = `{"messages":[{"info":{"role":"user","id":"msg_tui"},"parts":[{"type":"text","text":"From the terminal"}]}]}`
	if err := archives.Write("custom_api", []byte(entry)); err != nil {
		t.Fatal(err)
	}
	before := store.reads
	local, err := archives.history("local_model")
	if err != nil || len(local) != 0 || before != store.reads {
		t.Fatal("another provider was invalidated", err)
	}
	api, err := archives.history("custom_api")
	if err != nil || len(api) != 1 || api[0].Text != "From the terminal" {
		t.Fatal("checkpoint not visible", err)
	}
}

func TestNativeChatProjectionKeepsToolNamesAndReplyTime(t *testing.T) {
	archive := []byte(`{"messages":[{"info":{"id":"msg_a","role":"user","time":{"created":10}},"parts":[{"type":"text","text":"check"}]},{"info":{"role":"assistant","parentID":"msg_a","time":{"created":15,"completed":20}},"parts":[{"type":"tool","tool":"tracker_report_goal","state":{"input":{"private":"sensitive example"}}},{"type":"text","text":"**Done**"}]}]}`)
	turns, err := archiveTurns(archive, "local_model")
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := json.Marshal(turns)
	var v []struct {
		ReplyAt int64
		Steps   []string
	}
	if json.Unmarshal(raw, &v) != nil || len(v) != 1 || v[0].ReplyAt != 20 || len(v[0].Steps) != 1 || v[0].Steps[0] != "tracker_report_goal" || strings.Contains(string(raw), "sensitive example") {
		t.Fatalf("wrong native projection: %s", raw)
	}
}
