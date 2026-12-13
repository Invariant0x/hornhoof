package main

import (
	"context"
	"testing"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
)

func TestOneRefreshDropsLateResult(t *testing.T) {
	now := time.Now()
	const id = "codex"

	a := &agentModels{}

	sample := func(used float64) device.RateSnapshot {
		return device.RateSnapshot{
			Windows: map[string]device.Window{
				"seven_day": {Used: used},
			},
		}
	}

	a.rememberRates(id, sample(0.1), now.Add(-rateRefreshAfter-time.Second))

	unblock := make(chan struct{})
	started := make(chan struct{}, 1)
	f := func(ctx context.Context) (device.RateSnapshot, error) {
		select {
		case started <- struct{}{}:
		case <-ctx.Done():
			return device.RateSnapshot{}, ctx.Err()
		}
		select {
		case <-unblock:
			return sample(0.2), nil
		case <-ctx.Done():
			return device.RateSnapshot{}, ctx.Err()
		}
	}

	a.watchRates(id, f)

	if !a.refreshDue(now) {
		t.Fatal("refreshDue should return true to start a query")
	}

	select {
	case <-started:
	case <-time.After(2 * time.Second):
		t.Fatal("refresh goroutine did not start")
	}

	if a.refreshDue(now.Add(time.Second)) {
		select {
		case <-started:
			t.Fatal("duplicate refresh query spawned")
		default:
		}
	}

	a.forget(id)

	close(unblock)

	deadline := time.Now().Add(2 * time.Second)
	for {
		a.mu.RLock()
		busy := a.busy
		a.mu.RUnlock()
		if !busy {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("goroutine did not finish in time")
		}
		time.Sleep(5 * time.Millisecond)
	}

	readings := a.rateReadings(time.Now())
	if _, ok := readings[id]; ok {
		t.Fatal("forgotten id resurrected in rateReadings")
	}
}
