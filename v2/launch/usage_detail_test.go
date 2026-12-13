package main

import (
	"encoding/json"
	"fmt"
	"math"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"
)

func TestConnectionUsageDetail(t *testing.T) {
	d, a := trackerProject(t)
	p, err := a.team.models.catalog.Add("local_model", "Test account")
	if err != nil {
		t.Fatal(err)
	}
	path := "/api/team/connections/" + p.ID + "/usage"
	for _, tc := range []struct {
		method, path string
		want         int
	}{
		{"GET", path, 204},
		{"DELETE", path, 405},
	} {
		r := roomCall(a.local, tc.method, tc.path, "")
		if r.Code != tc.want {
			t.Fatalf("%s %s = %d, want %d", tc.method, tc.path, r.Code, tc.want)
		}
	}
	w := httptest.NewRecorder()
	a.team.teamRequest(w, httptest.NewRequest("GET", path, nil), person{Owner: true}, false)
	if w.Code != 403 {
		t.Fatal("remote owner denied")
	}
	now := time.Now().UTC().Add(-1 * time.Minute)
	write := func(agent, model string, at time.Time, n int64) {
		v := fmt.Sprintf(`{"messages":[{"info":{"id":"msg-1","modelID":%q,"role":"assistant","time":{"completed":%d},"tokens":{"total":%d}},"parts":[{"text":"PRIVATE_MARKER"}]}]}`, model, at.UnixMilli(), n)
		if err := d.WriteFile(archiveName(agent+p.ID), []byte(v)); err != nil {
			t.Fatal(err)
		}
	}
	write("", "model-a", now, 7)
	write("agent-b-", "model-b", now, 13)
	r := roomCall(a.local, "GET", path, "")
	var out struct {
		Total  int64            `json:"total"`
		Days   map[string]int64 `json:"days"`
		Models map[string]int64 `json:"models"`
	}
	if r.Code != 200 || json.Unmarshal(r.Body.Bytes(), &out) != nil || out.Total != 20 ||
		out.Days[now.Format("2006-01-02")] != 20 ||
		out.Models["model-a"] != 7 || out.Models["model-b"] != 13 {
		t.Fatalf("breakdown %d %s", r.Code, r.Body)
	}
	if strings.Contains(r.Body.String(), "PRIVATE_MARKER") {
		t.Fatal("private message leaked")
	}
}

type checkpointUsageStore struct {
	projectStore
	entered chan struct{}
	release chan struct{}
	once    sync.Once
}

func (s *checkpointUsageStore) ReadFile(name string) ([]byte, error) {
	data, err := s.projectStore.ReadFile(name)
	if name == "session-local_model.json" {
		s.once.Do(func() { close(s.entered); <-s.release })
	}
	return data, err
}

func TestCheckpointDuringUsageRead(t *testing.T) {
	disk, _ := trackerProject(t)
	s := &checkpointUsageStore{projectStore: disk, entered: make(chan struct{}), release: make(chan struct{})}
	now := time.Now()
	a := newApplication(s, "probe")
	store := a.team.rooms["orchestrator"].sessions.archives
	write := func(id string, n int) error {
		return store.Write(id, []byte(fmt.Sprintf(`{"messages":[{"info":{"role":"assistant","id":"turn1","time":{"completed":%d},"tokens":{"total":%d}}}]}`, now.UnixMilli(), n)))
	}
	if err := write("local_model", 10); err != nil {
		t.Fatal(err)
	}
	readDone := make(chan struct{})
	go func() { defer close(readDone); a.team.connectionUsage(now) }()
	select {
	case <-s.entered:
	case <-time.After(2 * time.Second):
		close(s.release)
		<-readDone
		t.Fatal("no read")
	}
	writeErr := make(chan error, 1)
	go func() { writeErr <- write("local_model", 34) }()
	timedOut := false
	select {
	case err := <-writeErr:
		if err != nil {
			t.Error(err)
		}
	case <-time.After(time.Second):
		timedOut = true
	}
	close(s.release)
	<-readDone
	if timedOut {
		<-writeErr
		t.Fatal("checkpoint blocked during usage read")
	}
	u := a.team.connectionUsage(now)
	if u["local_model"].Tokens != 34 {
		t.Fatal("stale cache after checkpoint", u)
	}
}

func TestUsageAllTimePreserved(t *testing.T) {
	d, a := trackerProject(t)
	old := time.Now().UTC().Add(-40 * 24 * time.Hour)
	v := fmt.Sprintf(`{"messages":[{"info":{"id":"old-1","role":"assistant","modelID":"local_model","time":{"completed":%d},"tokens":{"total":42}}}]}`, old.UnixMilli())
	if err := d.WriteFile(archiveName("local_model"), []byte(v)); err != nil {
		t.Fatal(err)
	}
	r := roomCall(a.local, "GET", "/api/team/connections/local_model/usage", "")
	if r.Code != 200 {
		t.Fatalf("status %d", r.Code)
	}
	var out struct {
		Periods map[string]struct {
			Total int64 `json:"total"`
		} `json:"periods"`
	}
	if err := json.Unmarshal(r.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	if len(out.Periods) != 4 {
		t.Fatalf("expected 4 periods, got %d", len(out.Periods))
	}
	if out.Periods["all"].Total != 42 {
		t.Fatal("all-time total not preserved")
	}
	if out.Periods["month"].Total != 0 {
		t.Fatal("monthly total should be zero")
	}
}

func TestUsageOverflowRejected(t *testing.T) {
	d, a := trackerProject(t)
	now := time.Now().UTC()
	v1 := fmt.Sprintf(`{"messages":[{"info":{"id":"ov-1","role":"assistant","modelID":"local_model","time":{"completed":%d},"tokens":{"total":%d}}}]}`, now.UnixMilli(), math.MaxInt64)
	if err := d.WriteFile(archiveName("a-local_model"), []byte(v1)); err != nil {
		t.Fatal(err)
	}
	v2 := fmt.Sprintf(`{"messages":[{"info":{"id":"ov-2","role":"assistant","modelID":"local_model","time":{"completed":%d},"tokens":{"total":1}}}]}`, now.UnixMilli())
	if !json.Valid([]byte(v1)) || !json.Valid([]byte(v2)) {
		t.Fatal("invalid overflow fixture")
	}
	if err := d.WriteFile(archiveName("b-local_model"), []byte(v2)); err != nil {
		t.Fatal(err)
	}
	r := roomCall(a.local, "GET", "/api/team/connections/local_model/usage", "")
	if r.Code != 500 {
		t.Fatalf("status %d, want 500", r.Code)
	}
}
