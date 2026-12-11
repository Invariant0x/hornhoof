package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
)

func companyCall(h http.Handler, method, body, origin string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, "http://127.0.0.1:18472/api/company", strings.NewReader(body))
	r.Header.Set("Content-Type", "application/json")
	r.Header.Set("Origin", origin)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	return w
}

func TestCreateCompanyOnceWithoutGoal(t *testing.T) {
	allowPreviewCompany(t)
	disk := testDisk(t)
	h := routes(disk, "test-boot-proof")
	const body = `{"name":"  Memphis  ","world":"egypt","scenario":"city"}`
	if res := companyCall(h, "POST", body, "https://other.example"); res.Code != 403 {
		t.Fatalf("foreign request returned %d", res.Code)
	}
	res := companyCall(h, "POST", body, "")
	if res.Code != 201 {
		t.Fatalf("creating the company without a goal: got %d, want 201", res.Code)
	}
	var state struct {
		Company struct{ ID, Name, World, Scenario string }
	}
	if err := json.Unmarshal(res.Body.Bytes(), &state); err != nil {
		t.Fatal(err)
	}
	if len(state.Company.ID) != 36 || state.Company.Name != "Memphis" || state.Company.World != "egypt" || state.Company.Scenario != "city" {
		t.Fatal(state)
	}
	for _, r := range []*httptest.ResponseRecorder{companyCall(h, "POST", body, ""), companyCall(routes(disk, "test-boot-proof"), "GET", "", "")} {
		if r.Code != 200 || r.Body.String() != res.Body.String() {
			t.Fatalf("lost result after retry or reopen: %d %s", r.Code, r.Body.String())
		}
	}
	if r := companyCall(h, "POST", strings.Replace(body, "Memphis", "Other", 1), ""); r.Code != 409 {
		t.Fatal("overwrote an existing company")
	}
}

func TestCompetingCompanyCreations(t *testing.T) {
	allowPreviewCompany(t)
	h := routes(testDisk(t), "test-boot-proof")
	var wg sync.WaitGroup
	codes := make(chan int, 2)
	for _, name := range []string{"One", "Two"} {
		wg.Add(1)
		go func() {
			defer wg.Done()
			codes <- companyCall(h, "POST", `{"name":"`+name+`","world":"cyberpunk","scenario":"studio"}`, "").Code
		}()
	}
	wg.Wait()
	close(codes)
	counts := map[int]int{}
	for code := range codes {
		counts[code]++
	}
	if counts[201] != 1 || counts[409] != 1 {
		t.Fatal(counts)
	}
}

func TestExistingDraftIsPreserved(t *testing.T) {
	allowPreviewCompany(t)
	d := testDisk(t)
	old := `{"goal":"` + strings.Repeat("x", 4000) + `"}`
	if err := d.WriteFile("goal.json", []byte(old)); err != nil {
		t.Fatal(err)
	}
	if err := d.WriteFile("start.json", []byte(`{"world":"egypt","scenario":"city"}`)); err != nil {
		t.Fatal(err)
	}
	h := routes(d, "test-boot-proof")
	r := companyCall(h, "GET", "", "")
	if r.Code != 200 || !strings.Contains(r.Body.String(), `"previous":{"world":"egypt","scenario":"city"}`) {
		t.Fatal(r.Body.String())
	}
	for _, body := range []string{`{"name":" ","world":"egypt","scenario":"city"}`, `{"name":"City","world":"egypt","scenario":"studio"}`, `{"name":"City","world":"egypt","scenario":"city","goal":"extra"}`} {
		if r := companyCall(h, "POST", body, ""); r.Code != 400 {
			t.Fatal(r.Code)
		}
	}
	if r := companyCall(h, "POST", `{"name":"City","world":"egypt","scenario":"city"}`, ""); r.Code != 201 {
		t.Fatal(r.Body.String())
	}
	raw, err := d.ReadFile("goal.json")
	if err != nil || string(raw) != old {
		t.Fatal("lost previous goal")
	}
}

func TestCompanyTemplateIsSeparateFromWorldScene(t *testing.T) {
	allowPreviewCompany(t)
	disk := testDisk(t)
	h := routes(disk, "test-boot-proof")
	const body = `{"name":"Memphis","world":"egypt","scenario":"city","template":"video_studio"}`
	if res := companyCall(h, "POST", strings.Replace(body, "video_studio", "unknown_kit", 1), ""); res.Code != 400 {
		t.Fatalf("unknown template: %d", res.Code)
	}
	if res := companyCall(h, "POST", body, ""); res.Code != 201 {
		t.Fatalf("company with a separate template: %d %s", res.Code, res.Body.String())
	}
	if res := companyCall(routes(disk, "test-boot-proof"), "GET", "", ""); !strings.Contains(res.Body.String(), `"template":"video_studio"`) || !strings.Contains(res.Body.String(), `"scenario":"city"`) {
		t.Fatal(res.Body.String())
	}
}

func TestCreateFromTemplateAloneAndIgnoreMalformedLegacyHint(t *testing.T) {
	d := testDisk(t)
	if err := d.WriteFile("start.json", []byte("{")); err != nil {
		t.Fatal(err)
	}
	h := routes(d, "test-boot-proof")
	if r := companyCall(h, "GET", "", ""); r.Code != 200 {
		t.Fatalf("legacy hint blocked first launch: %d", r.Code)
	}
	for _, tc := range []struct {
		body string
		code int
	}{
		{`{"world":"cyberpunk","name":"North","template":"not-a-kit"}`, 400},
		{`{"world":"cyberpunk","name":"North","template":"startup"}`, 201},
		{`{"world":"cyberpunk","name":"North","template":"startup"}`, 200},
	} {
		if r := companyCall(h, "POST", tc.body, ""); r.Code != tc.code {
			t.Fatalf("template-only create: %d, want %d: %s", r.Code, tc.code, r.Body.String())
		}
	}
	if data, err := d.ReadFile("start.json"); err != nil || string(data) != "{" {
		t.Fatal("legacy data changed")
	}
}

func allowPreviewCompany(t *testing.T) {
	t.Helper()
	old := packs
	packs = append([]worldPack(nil), packs...)
	for i := range packs {
		if packs[i].Availability == "preview" {
			packs[i].Availability = ""
		}
	}
	t.Cleanup(func() { packs = old })
}
