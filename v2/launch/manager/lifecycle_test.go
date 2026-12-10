package main

import (
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Run against a disposable engine with the release manager, which knows the image digests.
func TestPublishedDockerLifecycle(t *testing.T) {
	manager := os.Getenv("HORNHOOF_TEST_MANAGER")
	if manager == "" {
		t.Skip("set HORNHOOF_TEST_MANAGER for the Docker integration test")
	}
	run := func(args ...string) string {
		t.Helper()
		out, err := exec.Command(manager, args...).CombinedOutput()
		if err != nil {
			t.Fatalf("%v: %v\n%s", args, err, out)
		}
		return string(out)
	}
	prefix := fmt.Sprintf("qa-%x-", time.Now().UnixNano())
	one, two := prefix+"a", prefix+"b"
	for _, name := range []string{one, two} {
		name := name
		file, err := configPath(name)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() {
			if _, err := os.Stat(file); err == nil {
				if err := compose(name, file, "down"); err != nil {
					t.Errorf("cleanup %s: %v", name, err)
					return
				}
			}
			os.Remove(file)
			os.Remove(file + ".lock")
			os.Remove(filepath.Dir(file))
		})
	}
	find := func(name string) project {
		t.Helper()
		list, err := projects()
		if err != nil {
			t.Fatal(err)
		}
		for _, p := range list {
			if p.name == name {
				return p
			}
		}
		t.Fatalf("missing project %s", name)
		return project{}
	}
	run("create", one, "50")
	run("create", two, "75")
	a, b := find(one), find(two)
	if a.port == b.port || a.percent != 50 || b.percent != 75 {
		t.Fatal("invalid project configuration", a, b)
	}
	run("stop", one)
	run("resources", one, "100")
	if p := find(one); p.state == "running" || p.percent != 100 {
		t.Fatal("lost stopped state or profile", p)
	}
	if !healthy(b.port) {
		t.Fatal("changing the first project interrupted the second")
	}
	run("start", one)
	run("restart", one)
	if p := find(one); p.port != a.port || p.state != "running" {
		t.Fatal("lost project address or state", p)
	}
	r, err := http.Get(localURL(a.port))
	if err != nil {
		t.Fatal(err)
	}
	r.Body.Close()
	if r.StatusCode != 200 || !strings.Contains(run("list"), two) {
		t.Fatal("project missing from browser or list")
	}
}
