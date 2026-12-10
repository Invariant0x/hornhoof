package main

import (
	"github.com/Invariant0x/hornhoof/v2/launch/internal/projectdisk"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func testDisk(t *testing.T) *projectdisk.Disk {
	t.Helper()
	path := filepath.Join(t.TempDir(), "project.disk")
	if e := os.WriteFile(path, nil, 0600); e != nil {
		t.Fatal(e)
	}
	file, e := projectdisk.Open(path, 1<<20)
	if e != nil {
		t.Fatal(e)
	}
	t.Cleanup(func() { file.Close() })
	return file
}
func TestProjectGoal(t *testing.T) {
	handler := routes(testDisk(t))
	call := func(method, body, origin string) (int, string) {
		req := httptest.NewRequest(method, "http://127.0.0.1:18472/api/goal", strings.NewReader(body))
		req.Header.Set("Origin", origin)
		req.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		return w.Code, w.Body.String()
	}
	const origin = "http://127.0.0.1:18472"
	for _, tc := range []struct {
		method, value, origin string
		code                  int
	}{{"GET", "", "", 200}, {"PUT", `{"goal":" "}`, origin, 400}, {"PUT", `{"goal":"private"}`, "https://other.example", 403}, {"PUT", `{"goal":"Launch a beta"}`, origin, 200}} {
		if code, _ := call(tc.method, tc.value, tc.origin); code != tc.code {
			t.Errorf("%s %s: %d", tc.method, tc.value, code)
		}
	}
	if _, body := call("GET", "", ""); !strings.Contains(body, "Launch a beta") {
		t.Fatal("goal was not persisted")
	}
}
