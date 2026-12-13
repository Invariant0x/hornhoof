package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"crypto/sha256"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type usageTransportFixture struct {
	calls atomic.Int32
}

func (u *usageTransportFixture) RoundTrip(r *http.Request) (*http.Response, error) {
	if r.URL.String() != "https://api.anthropic.com/api/oauth/usage" || r.Method != "GET" || r.Header.Get("Authorization") != "Bearer demo-fixture" {
		return nil, fmt.Errorf("unexpected request")
	}
	n := u.calls.Add(1)
	return &http.Response{
		StatusCode: 200,
		Body:       io.NopCloser(strings.NewReader(fmt.Sprintf(`{"seven_day":{"utilization":%d}}`, n*11))),
	}, nil
}

func TestRestoredUsageCanRenew(t *testing.T) {
	old := http.DefaultTransport
	f := &usageTransportFixture{}
	http.DefaultTransport = f
	defer func() { http.DefaultTransport = old }()

	d := testDisk(t)
	a := newApplication(d, "local-owner")
	id := "claude"

	record := append([]byte{plan.BrowserEnvelope}, make([]byte, 88)...)
	if err := d.WriteFile(plan.ProfileFile(id), record); err != nil {
		t.Fatal(err)
	}

	var payload bytes.Buffer
	gz := gzip.NewWriter(&payload)
	tw := tar.NewWriter(gz)
	data := []byte(`{"claudeAiOauth":{"accessToken":"demo-fixture","expiresAt":4102444800000}}`)
	if err := tw.WriteHeader(&tar.Header{Name: ".credentials.json", Mode: 0600, Size: int64(len(data))}); err != nil {
		t.Fatal(err)
	}
	tw.Write(data)
	tw.Close()
	gz.Close()

	w := httptest.NewRecorder()
	r := httptest.NewRequest("PATCH", "http://localhost/api/plan-profile/claude", &payload)
	r.Header.Set("If-Match", fmt.Sprintf("%x", sha256.Sum256(record)))
	r.Header.Set("Authorization", "Bearer "+plan.Grant("local-owner", id))
	a.local.ServeHTTP(w, r)
	if w.Code != 204 {
		t.Fatal("restore", w.Code)
	}

	m := a.team.models
	m.mu.RLock()
	watch := m.watches[id]
	m.mu.RUnlock()
	if watch == nil {
		t.Fatal("no renewal scheduled")
	}

	sample, e := watch.read(context.Background())
	if e != nil || sample.Windows["seven_day"].Used != .22 {
		t.Fatal("cannot refresh when the owner manager exits", e)
	}

	record[1]++
	d.WriteFile(plan.ProfileFile(id), record)

	if _, e = watch.read(context.Background()); e == nil || f.calls.Load() != 2 {
		t.Fatal("old sample could refresh new profile")
	}
}
