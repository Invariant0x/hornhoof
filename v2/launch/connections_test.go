package main

import (
	"encoding/json"
	"testing"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func TestConnectionsSurviveReopen(t *testing.T) {
	disk := testDisk(t)
	h := routes(disk, "boot")

	add := func(base, name string) plan.Provider {
		t.Helper()
		b, _ := json.Marshal(map[string]string{"provider": base, "name": name})
		w := roomCall(h, "POST", "/api/connections", string(b))
		if w.Code != 201 {
			t.Fatalf("add %s: HTTP %d", name, w.Code)
		}
		var p plan.Provider
		if err := json.Unmarshal(w.Body.Bytes(), &p); err != nil {
			t.Fatal("decode:", err)
		}
		return p
	}

	a := add("local_model", "Alpha")
	b := add("local_model", "Beta")

	if a.ID == b.ID {
		t.Fatal("duplicate ids")
	}
	if !a.Custom || !b.Custom {
		t.Fatal("not marked custom")
	}
	if plan.ProviderID(a.ID) != "local_model" || plan.ProviderID(b.ID) != "local_model" {
		t.Fatal("wrong base")
	}

	app := newApplication(disk, "reboot")
	w := roomCall(app.local, "GET", "/api/plans", "")
	if w.Code != 200 {
		t.Fatalf("list: HTTP %d", w.Code)
	}
	var v struct {
		Providers []plan.Provider `json:"providers"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &v); err != nil {
		t.Fatal("decode list:", err)
	}
	found := map[string]bool{}
	for _, p := range v.Providers {
		found[p.ID] = true
	}
	if !found[a.ID] || !found[b.ID] {
		t.Fatal("connection lost after reopen")
	}
	if len(v.Providers) < len(plan.Providers)+2 {
		t.Fatal("missing providers")
	}
}
