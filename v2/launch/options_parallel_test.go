package main

import (
	"context"
	"sync"
	"testing"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
)

func TestOptionsParallel(t *testing.T) {
	a := &agentModels{}

	// Unrelated IDs can list concurrently.
	var wg sync.WaitGroup
	wg.Add(2)
	go func() {
		defer wg.Done()
		a.watchRates("alpha", nil, func(ctx context.Context) ([]device.ModelOption, error) {
			return []device.ModelOption{{ID: "m1", Name: "Alpha"}}, nil
		})
		if _, c := a.modelOptions(context.Background(), "alpha"); c != 200 {
			t.Errorf("alpha: got %d", c)
		}
	}()
	go func() {
		defer wg.Done()
		a.watchRates("beta", nil, func(ctx context.Context) ([]device.ModelOption, error) {
			return []device.ModelOption{{ID: "m2", Name: "Beta"}}, nil
		})
		if _, c := a.modelOptions(context.Background(), "beta"); c != 200 {
			t.Errorf("beta: got %d", c)
		}
	}()
	wg.Wait()

	// Duplicate request for an ID waiting on a channel returns 409.
	start := make(chan struct{})
	release := make(chan struct{})
	done := make(chan int, 1)
	a.watchRates("gamma", nil, func(ctx context.Context) ([]device.ModelOption, error) {
		close(start)
		<-release
		return []device.ModelOption{{ID: "m3", Name: "Gamma"}}, nil
	})
	go func() { _, c := a.modelOptions(context.Background(), "gamma"); done <- c }()
	select {
	case <-start:
	case <-time.After(2 * time.Second):
		t.Fatal("gamma fetch did not start")
	}
	_, c := a.modelOptions(context.Background(), "gamma")
	if c != 409 {
		t.Errorf("duplicate: got %d want 409", c)
	}

	// Confirm beta can resolve while gamma is still blocked.
	if _, c := a.modelOptions(context.Background(), "beta"); c != 200 {
		t.Errorf("beta during gamma block: got %d want 200", c)
	}

	// Release gamma exactly once and await completion via channel.
	close(release)
	select {
	case gc := <-done:
		if gc != 200 {
			t.Errorf("gamma: got %d want 200", gc)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("gamma did not complete after release")
	}

	// Closed context returns non-success.
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	a.watchRates("delta", nil, func(ctx context.Context) ([]device.ModelOption, error) {
		return []device.ModelOption{{ID: "m4", Name: "Delta"}}, nil
	})
	if _, c := a.modelOptions(ctx, "delta"); c == 200 {
		t.Error("cancelled context returned 200")
	}

	// Empty options callback returns 503.
	a.watchRates("empty", nil, func(ctx context.Context) ([]device.ModelOption, error) {
		return nil, nil
	})
	if _, c := a.modelOptions(context.Background(), "empty"); c != 503 {
		t.Errorf("empty options: got %d want 503", c)
	}
}
