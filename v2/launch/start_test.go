package main

import (
	"net/http/httptest"
	"strings"
	"testing"
)

func TestStartNeedsSavedGoalAndMatchingWorld(t *testing.T) {
	handler := routes(testDisk(t))
	call := func(method, path, body string, want int) string {
		t.Helper()
		req := httptest.NewRequest(method, "http://127.0.0.1:18472/api/"+path, strings.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		if w.Code != want {
			t.Fatalf("%s %s: got %d, want %d: %s", method, path, w.Code, want, w.Body.String())
		}
		return strings.TrimSpace(w.Body.String())
	}
	const scene = `{"world":"egypt","scenario":"village"}`
	call("PUT", "start", scene, 409)
	call("PUT", "goal", `{"goal":"Build a studio"}`, 200)
	call("PUT", "start", scene, 200)
	call("PUT", "start", `{"world":"cyberpunk","scenario":"village"}`, 400)
	call("PUT", "goal", `{"goal":"Ship it"}`, 200)
	if call("GET", "start", "", 200) != scene {
		t.Fatal("saved scene changed")
	}
}

func TestStarterArtworkAndLabels(t *testing.T) {
	for _, pack := range packs {
		ids := make(map[string]bool)
		if len(pack.Scenarios) == 0 {
			t.Errorf("%s has no starting scene", pack.ID)
		}
		for _, scene := range pack.Scenarios {
			if scene.ID == "" || ids[scene.ID] {
				t.Errorf("invalid scenario ID %q in %s", scene.ID, pack.ID)
			}
			ids[scene.ID] = true
			for language := range pack.Name {
				if scene.Name[language] == "" || scene.Detail[language] == "" {
					t.Errorf("%s/%s missing %s labels", pack.ID, scene.ID, language)
				}
				art := scene.Art[language]
				if art == "" {
					art = scene.Art["en"]
				}
				if _, err := assets.ReadFile("worlds/" + pack.ID + "/art/" + art); err != nil {
					t.Error(err)
				}
			}
		}
	}
}
