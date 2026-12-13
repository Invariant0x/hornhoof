package main

import (
	"context"
	"testing"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
)

func TestCheckModel(t *testing.T) {
	d, a := trackerProject(t)
	m := a.team.models
	const id = "antigravity"
	now := time.Now()

	fn := func(context.Context) ([]device.ModelOption, error) {
		return []device.ModelOption{
			{ID: "gemini-a", Name: "Sample", Efforts: []string{"low", "medium"}},
			{ID: "claude-b", Name: "Other"},
		}, nil
	}

	makeSnap := func() device.RateSnapshot {
		return device.RateSnapshot{
			Windows: map[string]device.Window{"seven_day": {Used: 1}},
			Groups: []device.RateGroup{
				{Name: "Gemini models", Windows: map[string]device.Window{"seven_day": {Used: 0.2}}},
				{Name: "Claude and GPT models", Windows: map[string]device.Window{"seven_day": {Used: 1}}, Blocked: true},
			},
		}
	}

	// Allowed selection returns 200.
	m.rememberRates(id, makeSnap(), now)
	m.watchRates(id, nil, fn)
	if c := m.checkNativeChoice(context.Background(), id, "gemini-a", "medium"); c != 200 {
		t.Errorf("allowed = %d want 200", c)
	}
	if m.available(id) {
		t.Error("preview activated runtime")
	}

	// Stale rates return 409.
	m.rememberRates(id, makeSnap(), now.Add(-9*time.Minute))
	if c := m.checkNativeChoice(context.Background(), id, "gemini-a", "medium"); c != 409 {
		t.Errorf("stale = %d want 409", c)
	}

	// Future-dated rates return 409.
	m.rememberRates(id, makeSnap(), now.Add(time.Hour))
	if c := m.checkNativeChoice(context.Background(), id, "gemini-a", "medium"); c != 409 {
		t.Errorf("future = %d want 409", c)
	}
	if m.available(id) {
		t.Error("preview activated runtime")
	}

	// Fake model returns 422.
	m.rememberRates(id, makeSnap(), now)
	if c := m.checkNativeChoice(context.Background(), id, "forged", ""); c != 422 {
		t.Errorf("fake = %d want 422", c)
	}

	// Deny unauthorized method.
	w := roomCall(a.local, "GET", "/api/team/connections/"+id+"/models/check", "")
	if w.Code != 405 {
		t.Errorf("GET = %d want 405", w.Code)
	}

	// No assignment mutation.
	if chosen, _ := readConnection(d, "orchestrator"); chosen != "" {
		t.Error("selection changed")
	}
}

func TestCheckModelHTTP(t *testing.T) {
	d, a := trackerProject(t)
	m := a.team.models
	const id = "codex"
	const path = "/api/team/connections/codex/models/check"

	calls := 0
	m.rememberRates(id, device.RateSnapshot{
		Windows: map[string]device.Window{"seven_day": {Used: 0.2}},
	}, time.Now())
	m.watchRates(id, nil, func(context.Context) ([]device.ModelOption, error) {
		calls++
		return []device.ModelOption{{ID: "current", Name: "Active"}}, nil
	})

	// Successful POST returns 204.
	w := roomCall(a.local, "POST", path, `{"model":"current"}`)
	if w.Code != 204 {
		t.Errorf("valid = %d want 204", w.Code)
	}
	if w.Header().Get("X-Hornhoof-Quota-Ms") == "" {
		t.Error("missing X-Hornhoof-Quota-Ms header on 204")
	}

	// Unsupported offered effort returns 422.
	if w := roomCall(a.local, "POST", path, `{"model":"current","effort":"high"}`); w.Code != 422 {
		t.Errorf("unsupported effort = %d want 422", w.Code)
	}

	// Blank selection returns 400 with zero additional callbacks.
	before := calls
	if w := roomCall(a.local, "POST", path, `{"model":""}`); w.Code != 400 {
		t.Errorf("blank = %d want 400", w.Code)
	}
	if calls != before {
		t.Errorf("blank triggered %d additional callbacks", calls-before)
	}

	// No assignment mutation.
	if chosen, _ := readConnection(d, "orchestrator"); chosen != "" {
		t.Error("selection changed")
	}
}
