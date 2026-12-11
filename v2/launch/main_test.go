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
			for _, text := range []string{"Get started", `role="combobox"`, `role="listbox"`, `role="option"`, "world-grid", "progress-track", "company-name", `rel="icon"`, `name="description"`, `fetchpriority="high"`, `srcset="`} {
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
		ID           string
		Availability string
		Name         map[string]string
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
		files := []string{"art/preview-288.webp", "art/preview-576.webp"}
		if p.Availability != "soon" {
			files = append(files, "art/look.css")
		}
		for _, file := range files {
			a := httptest.NewRecorder()
			serve(a, httptest.NewRequest(http.MethodGet, "/worlds/"+p.ID+"/"+file, nil))
			if a.Code != 200 || a.Body.Len() == 0 {
				t.Errorf("missing %s/%s", p.ID, file)
			}
		}
	}
}

func TestFavicon(t *testing.T) {
	w := httptest.NewRecorder()
	serve(w, httptest.NewRequest(http.MethodGet, "/ui/favicon.svg", nil))
	if w.Code != 200 || !strings.Contains(w.Body.String(), "<svg") {
		t.Fatal("missing Hornhoof favicon")
	}
}

func TestWorldIntroductionForEachTemplate(t *testing.T) {
	for _, pack := range packs {
		if pack.Availability == "soon" {
			continue
		}
		for lang := range pack.Name {
			if pack.TemplateGuide[lang] == "" {
				t.Errorf("%s needs a template guide for %s", pack.ID, lang)
			}
		}
	}
}

func TestWorkspaceBundleNegotiatesGzip(t *testing.T) {
	for _, tc := range []struct{ accept, want string }{{"br, gzip", "gzip"}, {"gzip;q=0", ""}, {"identity", ""}} {
		r := httptest.NewRequest("GET", "/ui/runtime/window.js", nil)
		r.Header.Set("Accept-Encoding", tc.accept)
		w := httptest.NewRecorder()
		serve(w, r)
		if w.Code != 200 || w.Header().Get("Content-Encoding") != tc.want || w.Header().Get("Vary") != "Accept-Encoding" {
			t.Fatalf("bundle with %q: status %d, encoding %q", tc.accept, w.Code, w.Header().Get("Content-Encoding"))
		}
	}
}
