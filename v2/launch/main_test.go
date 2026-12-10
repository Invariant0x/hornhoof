package main

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestFirstScreen(t *testing.T) {
	for _, path := range []string{"/", "/api/health", "/unknown"} {
		w := httptest.NewRecorder()
		serve(w, httptest.NewRequest(http.MethodGet, path, nil))
		switch path {
		case "/":
			for _, text := range []string{"Choose your world", "Cyberpunk", "Ancient Egypt"} {
				if !strings.Contains(w.Body.String(), text) {
					t.Errorf("missing %s", text)
				}
			}
		case "/api/health":
			if w.Code != 200 || w.Body.String() != identity {
				t.Fatal("incorrect health response")
			}
		default:
			if w.Code != 404 {
				t.Errorf("%s returned %d", path, w.Code)
			}
		}
	}
}
