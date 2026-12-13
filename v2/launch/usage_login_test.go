package main

import (
	"context"
	"testing"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
)

func TestUsageRequiresSignIn(t *testing.T) {
	m := &agentModels{}
	id := "claude"
	m.watchRates(id, func(context.Context) (device.RateSnapshot, error) {
		return device.RateSnapshot{}, device.ErrUsageLogin
	})
	if !m.refreshDue(time.Now().Add(time.Second)) {
		t.Fatal("expected refreshDue true")
	}
	deadline := time.Now().Add(time.Second)
	for time.Now().Before(deadline) {
		if m.signInRequired()[id] {
			break
		}
		time.Sleep(time.Millisecond)
	}
	if !m.signInRequired()[id] {
		t.Fatal("expected signInRequired true")
	}
	if m.refreshDue(time.Now().Add(time.Hour)) {
		t.Fatal("expected refreshDue false")
	}
	m.forget(id)
	if m.signInRequired()[id] {
		t.Fatal("expected signInRequired false after forget")
	}
}
