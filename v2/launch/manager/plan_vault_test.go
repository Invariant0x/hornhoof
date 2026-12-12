package main

import (
	"io"
	"net/http"
	"net/http/httptest"
	"slices"
	"testing"
)

func TestConsoleIntentBeforeRestore(t *testing.T) {
	for _, tc := range []struct {
		name       string
		restore    bool
		postStatus int
		wantErr    bool
		wantCalls  []string
	}{
		{"restore_404", true, 204, true, []string{"POST:connecting", "GET", "POST:failed"}},
		{"restore_403", true, 403, true, []string{"POST:connecting"}},
		{"no_restore", false, 204, false, []string{"POST:connecting"}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var calls []string
			srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.Method == http.MethodPost {
					b, _ := io.ReadAll(r.Body)
					calls = append(calls, "POST:"+string(b))
					w.WriteHeader(tc.postStatus)
				} else {
					calls = append(calls, "GET")
					w.WriteHeader(404)
				}
			}))
			v := planVault{url: srv.URL + "/api/plan-profile/claude"}
			_, err := v.startConsole(tc.restore)
			srv.Close()
			if (err != nil) != tc.wantErr {
				t.Fatalf("err=%v want=%v", err, tc.wantErr)
			}
			if !slices.Equal(calls, tc.wantCalls) {
				t.Fatalf("calls=%v want=%v", calls, tc.wantCalls)
			}
		})
	}
}
