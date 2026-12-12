package main

import (
	"bytes"
	"errors"
	"strings"
	"testing"
)

type failFinalWrite struct {
	projectStore
	failed   bool
	attempts int
}

func (s *failFinalWrite) WriteFile(key string, data []byte) error {
	if key == transcript {
		if bytes.Contains(data, []byte(`"state":"running"`)) {
			s.attempts++
		}
		if !s.failed && bytes.Contains(data, []byte(`"state":"failed"`)) {
			s.failed = true
			return errors.New("temporary storage failure")
		}
	}
	return s.projectStore.WriteFile(key, data)
}
func TestRoomReconcilesFailedFinalWriteWithoutResending(t *testing.T) {
	d := &failFinalWrite{projectStore: testDisk(t)}
	a := newApplication(d, "test")
	r := a.team.room(teamAgent{ID: "orchestrator", Name: "Orchestrator"})
	a.team.binary.path = "/missing-hornhoof-qa-provider"
	a.team.models.set("local_model", modelConnection{Model: "qa", Protocol: "openai"})
	r.loaded = true
	r.busy = true
	r.pending = []agentTurn{{agentInput: agentInput{ID: "msg_recover", Provider: "local_model", Text: "hello"}, State: "queued", RequestedBy: "owner"}}
	r.deliver()
	if !d.failed {
		t.Fatal("did not exercise storage recovery")
	}
	view, status := r.view("qa", nil, "owner")
	if status != 200 || len(view.Turns) != 1 || view.Turns[0].State != "failed" || d.attempts != 1 {
		t.Fatalf("failed to reconcile: %d %+v starts=%d", status, view.Turns, d.attempts)
	}
	data, e := d.ReadFile(transcript)
	if e != nil || !bytes.Contains(data, []byte(`"state":"failed"`)) {
		t.Fatal("final status is not durable")
	}
}
func TestHumanReadPreservesAgentDelivery(t *testing.T) {
	d, a := trackerProject(t)
	agent := teamAgent{ID: "orchestrator"}
	h := a.local
	roomCall(h, "POST", "/api/agents/orchestrator/inbox", `{"id":"r1","text":"Review the launch"}`)
	roomCall(h, "POST", "/api/agents/orchestrator/inbox/read", `{"all":true}`)
	a = newApplication(d, "next")
	letters, status := a.team.room(agent).mail.pull()
	if status != 200 || len(letters) != 1 || letters[0].Unread {
		t.Fatal("human read removed pending delivery", status, len(letters))
	}
	if _, s := a.team.callMail(agent, directory{}, "read", toolArgs{ID: letters[0].ID}); s != 200 {
		t.Fatal("agent acknowledgement", s)
	}
	a = newApplication(d, "next-again")
	letters, status = a.team.room(agent).mail.pull()
	if status != 200 || len(letters) != 0 {
		t.Fatal("agent receipt not durable")
	}
}
func TestMailboxFailureIsIsolatedFromConversation(t *testing.T) {
	d, a := trackerProject(t)
	if e := d.WriteFile("letters-orchestrator.json", []byte("damaged")); e != nil {
		t.Fatal(e)
	}
	r := roomCall(a.local, "GET", "/api/orchestrator", "")
	if r.Code != 200 || strings.Contains(r.Body.String(), `"inbox":`) {
		t.Fatalf("mail broke chat: %d %s", r.Code, r.Body.String())
	}
	if r := roomCall(a.local, "GET", "/api/agents/orchestrator/inbox", ""); r.Code != 500 {
		t.Fatal("mail error was hidden")
	}
}
