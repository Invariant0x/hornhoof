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

func TestReadingCutoff(t *testing.T) {
	const cutoff = 5 * time.Minute
	now := time.Now()
	const id = "codex"
	m := &agentModels{}
	win := device.RateSnapshot{Windows: map[string]device.Window{"seven_day": {Used: 0.5}}}

	// One second before five-minute cutoff: present in rateReadings.
	m.rememberRates(id, win, now.Add(-cutoff+time.Second))
	m.watchRates(id, func(context.Context) (device.RateSnapshot, error) { return win, nil })
	if _, ok := m.rateReadings(now)[id]; !ok {
		t.Fatal("reading should be present one second before cutoff")
	}

	// At exactly five minutes: absent from rateReadings.
	m.rememberRates(id, win, now.Add(-cutoff))
	m.watchRates(id, func(context.Context) (device.RateSnapshot, error) { return win, nil })
	if _, ok := m.rateReadings(now)[id]; ok {
		t.Fatal("reading should be absent at exactly five minutes")
	}

	// lastRates retains the .At timestamp.
	if v, ok := m.lastRates(now)[id]; !ok {
		t.Fatal("lastRates should retain expired reading")
	} else if v.At != now.Add(-cutoff).UnixMilli() {
		t.Fatal("lastRates .At timestamp mismatch")
	}

	// Future measurement is never in rateReadings.
	m.rememberRates(id, win, now.Add(time.Minute))
	m.watchRates(id, func(context.Context) (device.RateSnapshot, error) { return win, nil })
	if _, ok := m.rateReadings(now)[id]; ok {
		t.Fatal("future measurement should not appear in rateReadings")
	}
}

func TestNextRateRead(t *testing.T) {
	now := time.Unix(1800000000, 0)

	// Snapshot with an elapsed main window and a future group reset 20s ahead.
	snap := device.RateSnapshot{
		Windows: map[string]device.Window{
			"seven_day": {Used: 0.3, ResetsAt: now.Unix() - 10},
		},
		Groups: []device.RateGroup{
			{
				Name: "other",
				Windows: map[string]device.Window{
					"five_hour": {Used: 0.1, ResetsAt: now.Add(20 * time.Second).Unix()},
				},
			},
		},
	}

	if got := nextRateRead(now, snap); !got.Equal(now.Add(20 * time.Second)) {
		t.Fatalf("nextRateRead with future group reset: got %v, want %v", got, now.Add(20*time.Second))
	}

	// Empty snapshot: no future reset, falls back to rateRefreshAfter.
	if got := nextRateRead(now, device.RateSnapshot{}); !got.Equal(now.Add(rateRefreshAfter)) {
		t.Fatalf("nextRateRead with empty snapshot: got %v, want %v", got, now.Add(rateRefreshAfter))
	}
}
