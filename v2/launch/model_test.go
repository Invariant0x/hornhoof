package main

import (
	"net/http/httptest"
	"strings"
	"testing"
)

func TestModelKeyStaysWithinLocalWizard(t *testing.T) {
	h := routes(testDisk(t), "boot")
	for _, tc := range []struct {
		origin, body string
		status       int
	}{
		{"https://unrelated.example", `{}`, 403},
		{"http://localhost:8123", `{"model":"test","baseUrl":"http://example.com","key":"fixture","protocol":"openai"}`, 400},
	} {
		r := httptest.NewRequest("POST", "http://localhost:8123/api/model/custom_api", strings.NewReader(tc.body))
		r.Header.Set("Origin", tc.origin)
		r.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		if w.Code != tc.status || strings.Contains(w.Body.String(), "fixture") {
			t.Errorf("got %d, want %d", w.Code, tc.status)
		}
	}
}
