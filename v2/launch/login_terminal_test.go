package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestPrivateLoginTerminalBoundary(t *testing.T) {
	d, _ := trackerProject(t)

	keys := map[string][]byte{
		"claude":      make([]byte, 32),
		"antigravity": make([]byte, 32),
		"codex":       make([]byte, 32),
	}
	data, err := json.Marshal(keys)
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("HORNHOOF_PROFILE_PUBLIC_KEYS", string(data))

	a := newApplication(d, "login")

	type denial struct {
		name   string
		suffix string
		origin string
	}

	denials := []denial{
		{"missing origin", "claude", ""},
		{"foreign origin claude", "claude", "http://evil.example"},
		{"same origin codex", "codex", "http://localhost"},
		{"antigravity with query", "antigravity?all=1", "http://localhost"},
	}

	for _, tc := range denials {
		t.Run(tc.name, func(t *testing.T) {
			req := httptest.NewRequest("GET", "http://localhost/api/login-terminal/"+tc.suffix, nil)
			if tc.origin != "" {
				req.Header.Set("Origin", tc.origin)
			}
			rr := httptest.NewRecorder()
			a.local.ServeHTTP(rr, req)
			if rr.Code != http.StatusForbidden {
				t.Fatalf("expected 403, got %d", rr.Code)
			}
		})
	}

	t.Run("plans capabilities", func(t *testing.T) {
		w := roomCall(a.local, "GET", "/api/plans", "")
		if w.Code != http.StatusOK {
			t.Fatalf("expected 200 from /api/plans, got %d", w.Code)
		}
		var v struct {
			TerminalLogin []string
		}
		if err := json.Unmarshal(w.Body.Bytes(), &v); err != nil {
			t.Fatalf("unmarshal plans: %v", err)
		}
		if len(v.TerminalLogin) != 2 {
			t.Fatalf("expected 2 terminal login providers, got %d", len(v.TerminalLogin))
		}
	})
}
