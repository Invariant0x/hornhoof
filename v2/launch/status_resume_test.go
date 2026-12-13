package main

import (
	"testing"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
)

func TestStatusResume(t *testing.T) {
	now := time.Now()
	id := "claude"
	at := now.Add(-time.Hour)
	snap := device.RateSnapshot{Windows: map[string]device.Window{"seven_day": {Used: .43}}}

	a := &agentModels{}
	a.rememberRates(id, snap, at)
	a.watchRates(id, nil)

	// Repeated lastRates calls do not advance original At or extend deadline.
	for _, n := range []int{0, 40, 299, 300, 600} {
		v := a.lastRates(now.Add(time.Duration(n) * time.Second))[id]
		if v.At != at.UnixMilli() || v.RecheckUntil != now.Add(5*time.Minute).UnixMilli() {
			t.Fatalf("renewed timestamp %#v", v)
		}
	}

	// New successful reading starts independent cycle.
	a.rememberRates(id, snap, now.Add(time.Hour))
	if len(a.lastRates(now.Add(time.Hour))) != 0 {
		t.Fatal("stale after successful refresh")
	}
	if a.lastRates(now.Add(2*time.Hour))[id].RecheckUntil != now.Add(2*time.Hour+5*time.Minute).UnixMilli() {
		t.Fatal("not reset")
	}

	// Authorization overrides.
	a.markUsageLoginLocked(id)
	if a.lastRates(now.Add(2*time.Hour))[id].RecheckUntil != 0 {
		t.Fatal("renew blocked")
	}

	a.forget(id)
	if len(a.lastRates(now)) != 0 {
		t.Fatal("leaked")
	}
}
