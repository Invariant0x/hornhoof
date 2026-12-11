package main

import (
	"encoding/json"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestOptionalPlansAvailableBeforeCompanyCreation(t *testing.T) {
	h := routes(testDisk(t), "test-boot-proof")
	req := httptest.NewRequest("GET", "http://127.0.0.1:18472/api/plans", nil)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), `"codex"`) {
		t.Fatalf("missing provider choices before creating a company: %d", w.Code)
	}
	var state struct {
		Providers []struct {
			ID, Method string
			Custom     bool
		}
	}
	if err := json.Unmarshal(w.Body.Bytes(), &state); err != nil {
		t.Fatal(err)
	}
	methods := map[string]string{"claude": "console", "codex": "device", "kimi": "device", "glm": "model", "antigravity": "console", "custom_api": "model", "local_model": "model"}
	for _, p := range state.Providers {
		if methods[p.ID] != p.Method || p.Custom != (p.ID == "custom_api" || p.ID == "local_model") || !plan.Valid(p.ID) {
			t.Errorf("wrong connection for %s: %q, custom=%t", p.ID, p.Method, p.Custom)
		}
		delete(methods, p.ID)
	}
	if len(methods) != 0 {
		t.Fatalf("missing providers: %v", methods)
	}
	r := companyCall(h, "GET", "", "")
	if r.Code != 200 || strings.TrimSpace(r.Body.String()) != `{"company":null}` {
		t.Fatal(r.Body.String())
	}
}
func TestConfirmedLoginCanWaitForAnActualModelReply(t *testing.T) {
	store := testDisk(t)
	if err := store.WriteFile(plan.ProfileFile("claude"), append([]byte{3}, make([]byte, 96)...)); err != nil {
		t.Fatal(err)
	}
	req := httptest.NewRequest("GET", "http://localhost:8123/api/plans", nil)
	w := httptest.NewRecorder()
	routes(store, "boot").ServeHTTP(w, req)
	if !strings.Contains(w.Body.String(), `"pending":["claude"]`) || !strings.Contains(w.Body.String(), `"connected":[]`) {
		t.Fatal("saved authorization incorrectly reported as ready")
	}
}

func TestSingleWizardPreview(t *testing.T) {
	if !strings.Contains(page, `id="preview-art"`) || strings.Contains(page, `id="template-option"><label class="card">`) {
		t.Fatal("template chooser still renders a grid of illustrations")
	}
	if !strings.Contains(page, `aria-valuemax="5"`) {
		t.Fatal("missing optional fifth step")
	}
}

func TestOnlyMachineCanStoreItsProviderProfile(t *testing.T) {
	store := testDisk(t)
	h := routes(store, "test-boot-proof")
	call := func(method, id, token, origin, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, "http://127.0.0.1:18472/api/plan-profile/"+id, strings.NewReader(body))
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		req.Header.Set("Origin", origin)
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		return w
	}
	blob := "\x01" + strings.Repeat("sealed", 9)
	proof := plan.Grant("test-boot-proof", "codex")
	if w := call("DELETE", "codex", proof, "", ""); w.Code != 405 || !strings.Contains(w.Header().Get("Allow"), "PATCH") {
		t.Fatalf("profile response omits restore method: %d %q", w.Code, w.Header().Get("Allow"))
	}
	for _, test := range []struct {
		method, id, token, origin, body string
		want                            int
	}{
		{"GET", "codex", "", "", "", 403}, {"GET", "codex", proof, "", "", 404},
		{"PUT", "codex", proof, "http://127.0.0.1:18472", blob, 403}, {"PUT", "claude", proof, "", blob, 403},
		{"POST", "codex", proof, "", "connecting", 204}, {"POST", "codex", proof, "", "unrecognized", 400},
		{"POST", "claude", proof, "", "failed", 403},
		{"PUT", "codex", proof, "", "test", 400}, {"PUT", "codex", proof, "", blob, 204},
	} {

		if w := call(test.method, test.id, test.token, test.origin, test.body); w.Code != test.want {
			t.Errorf("%s %s got %d, want %d", test.method, test.id, w.Code, test.want)
		}
	}
	w := httptest.NewRecorder()
	req := httptest.NewRequest("GET", "http://localhost:18472/api/plans", nil)
	routes(store, "next-boot-proof").ServeHTTP(w, req)
	if !strings.Contains(w.Body.String(), `"connected":["codex"]`) || strings.Contains(w.Body.String(), "sealed") {
		t.Fatal("wrong public status")
	}
	if w := call("GET", "codex", proof, "", ""); w.Code != 200 || w.Body.String() != blob {
		t.Fatal("sealed profile did not round trip")
	}
}
