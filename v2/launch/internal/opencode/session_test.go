package opencode

import (
	"context"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestHealthReadHasNoJSONBodyAndAuthenticates(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		user, password, ok := r.BasicAuth()
		if !ok || user != "opencode" || password != "fixture" {
			t.Error("missing runtime authentication")
		}
		if r.Header.Get("Content-Type") != "" {
			t.Error("a health request must not announce a JSON request body")
		}
		w.Write([]byte(`{"healthy":true}`))
	}))
	defer server.Close()
	s := Session{URL: server.URL, Password: "fixture"}
	var health struct{ Healthy bool }
	if err := s.call(context.Background(), "GET", "/global/health", nil, &health); err != nil || !health.Healthy {
		t.Fatal("health read failed", err)
	}
}
