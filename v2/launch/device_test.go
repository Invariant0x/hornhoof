package main

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

// Only a deliberate action from the local wizard may start a device login.
func TestBrowserDeviceBoundary(t *testing.T) {
	h := routes(testDisk(t), "boot")
	for _, tc := range []struct {
		method, path, origin string
		want                 int
	}{
		{"POST", "/api/device/codex", "https://other.example", 403},
		{"POST", "/api/device/codex", "", 403},
		{"GET", "/api/device/codex", "", 403},
		{"POST", "/api/device/other", "http://localhost:8123", 404},
	} {
		r := httptest.NewRequest(tc.method, "http://localhost:8123"+tc.path, nil)
		r.Header.Set("Origin", tc.origin)
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		if w.Code != tc.want {
			t.Errorf("%s %s: got %d, want %d", tc.method, tc.path, w.Code, tc.want)
		}
		if w.Code == http.StatusAccepted {
			t.Fatal("unauthorized provider start")
		}
	}
}
