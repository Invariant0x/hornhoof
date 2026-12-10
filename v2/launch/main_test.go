package main

import (
	"encoding/json"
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
			for _, text := range []string{"Choose your world", "world-grid"} {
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

func TestWorldCatalog(t *testing.T) {
	w := httptest.NewRecorder()
	serve(w, httptest.NewRequest(http.MethodGet, "/worlds.json", nil))
	if w.Code != http.StatusOK {
		t.Fatalf("catalog status %d", w.Code)
	}
	var packs []struct {
		ID   string
		Name map[string]string
	}
	if err := json.Unmarshal(w.Body.Bytes(), &packs); err != nil {
		t.Fatal(err)
	}
	if len(packs) < 2 {
		t.Fatal("missing world packs")
	}
	for _, p := range packs {
		if p.Name["en"] == "" || p.Name["ru"] == "" {
			t.Fatalf("missing name for %s", p.ID)
		}
		for _, file := range []string{"art/look.css", "art/preview.jpg"} {
			a := httptest.NewRecorder()
			serve(a, httptest.NewRequest(http.MethodGet, "/worlds/"+p.ID+"/"+file, nil))
			if a.Code != 200 || a.Body.Len() == 0 {
				t.Errorf("missing %s/%s", p.ID, file)
			}
		}
	}
}
