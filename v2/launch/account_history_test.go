package main

import "testing"

func TestProfileHistoryIsolation(t *testing.T) {
	d := testDisk(t)
	a := newApplication(d, "boot")
	p1, e := a.team.models.catalog.Add("local_model", "Alpha")
	if e != nil {
		t.Fatal(e)
	}
	p2, e := a.team.models.catalog.Add("local_model", "Beta")
	if e != nil {
		t.Fatal(e)
	}
	room := a.team.room(teamAgent{ID: "orchestrator"})
	if e := room.sessions.archives.Write(p1.ID, []byte(`{"messages":[{"info":{"role":"user","id":"msg_alpha"},"parts":[{"type":"text","text":"Alpha message"}]}]}`)); e != nil {
		t.Fatal(e)
	}
	if e := room.sessions.archives.Write(p2.ID, []byte(`{"messages":[{"info":{"role":"user","id":"msg_beta"},"parts":[{"type":"text","text":"Beta message"}]}]}`)); e != nil {
		t.Fatal(e)
	}
	b := newApplication(d, "boot2")
	rows, e := b.team.room(teamAgent{ID: "orchestrator"}).turns()
	if e != nil {
		t.Fatal(e)
	}
	if len(rows) != 2 {
		t.Fatalf("expected 2 turns, got %d", len(rows))
	}
	found := map[string]bool{}
	for _, r := range rows {
		found[r.Provider] = true
	}
	if !found[p1.ID] || !found[p2.ID] {
		t.Fatal("missing provider history")
	}
	rows, e = b.team.room(teamAgent{ID: "agent_other"}).turns()
	if e != nil || len(rows) != 0 {
		t.Fatal("cross-agent leak")
	}
}
