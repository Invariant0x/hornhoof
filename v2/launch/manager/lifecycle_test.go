package main

import (
	"fmt"
	"io"
	"math"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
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
	runInput := func(input string, args ...string) string {
		t.Helper()
		cmd := exec.Command(manager, args...)
		cmd.Stdin = strings.NewReader(input)
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("%v: %v\n%s", args, err, out)
		}
		return string(out)
	}
	run := func(args ...string) string { t.Helper(); return runInput("", args...) }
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
				cmd := exec.Command(manager, "delete", name)
				cmd.Stdin = strings.NewReader(name + "\n")
				if out, e := cmd.CombinedOutput(); e != nil {
					t.Errorf("cleanup %s: %s %v", name, out, e)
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
	run("create", two, "75", "40")
	if output := runInput("999999999\nQ\n"); strings.Count(output, "Hornhoof projects") != 2 {
		t.Fatal("a rejected choice should return to the project menu")
	}
	a, b := find(one), find(two)
	if a.port == b.port || a.percent != 50 || b.percent != 75 || a.disk != 20 || b.disk != 40 {
		t.Fatal("invalid project configuration", a, b)
	}
	c, e := dockerCapacity()
	if e != nil {
		t.Fatal(e)
	}
	for _, p := range []project{a, b} {
		cap, e := makeLimits(c.cpus, c.memory, p.percent)
		if e != nil {
			t.Fatal(e)
		}
		cpu, _ := strconv.ParseFloat(cap.cpu, 64)
		if math.Abs(p.cpu-cpu) > 1e-5 || p.memory != cap.mib {
			t.Fatal("Docker did not enforce selected profile", p)
		}
		security, e := docker("inspect", "-f", `{{.HostConfig.PidsLimit}} {{.HostConfig.ReadonlyRootfs}} {{.Config.User}} {{.HostConfig.CapDrop}} {{.HostConfig.Privileged}} {{len .Mounts}} {{(index .Mounts 0).Destination}}`, p.id)
		if e != nil || security != "256 true 65532:65532 [ALL] false 1 /data" {
			t.Fatal("Unexpected isolation", security, e)
		}
	}
	company := func(method string, port int, body string) string {
		t.Helper()
		req, err := http.NewRequest(method, localURL(port)+"api/company", strings.NewReader(body))
		if err != nil {
			t.Fatal(err)
		}
		req.Header.Set("Content-Type", "application/json")
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		data, err := io.ReadAll(resp.Body)
		if err != nil || resp.StatusCode != 200 && resp.StatusCode != 201 {
			t.Fatal(resp.Status, string(data), err)
		}
		return strings.TrimSpace(string(data))
	}
	saved := company("POST", a.port, `{"name":"Studio One","world":"cyberpunk","scenario":"studio"}`)
	if !strings.Contains(saved, "Studio One") || company("GET", b.port, "") != `{"company":null}` {
		t.Fatal("Companies not isolated")
	}
	for _, input := range []string{"\n", two + "\n", one} {
		if !strings.Contains(runInput(input, "delete", one), "cancelled") || find(one).id != a.id {
			t.Fatal("Deletion did not cancel")
		}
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
	if company("GET", a.port, "") != saved {
		t.Fatal("Company did not survive resource change and restart")
	}
	run("update", one)
	if company("GET", a.port, "") != saved {
		t.Fatal("Company did not survive update")
	}
	runInput(one+"\n", "delete", one)
	file, _ := configPath(one)
	if _, e := os.Stat(filepath.Dir(file)); !os.IsNotExist(e) {
		t.Fatal("Project files remain after delete", e)
	}
	if !healthy(b.port) || find(two).id != b.id {
		t.Fatal("Deletion affected the other project")
	}
	run("stop", two)
	runInput(two+"\n", "delete", two)

}

func TestCreatePreservesExistingDisk(t *testing.T) {
	manager := os.Getenv("HORNHOOF_TEST_MANAGER")
	if manager == "" {
		t.Skip("requires Docker release manager")
	}
	name := fmt.Sprintf("qa-orphan-%x", time.Now().UnixNano())
	volume := "hh-v2-" + name + "_data"
	if _, err := docker("volume", "create", volume); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		file, _ := configPath(name)
		if _, err := os.Stat(file); err == nil {
			cmd := exec.Command(manager, "delete", name)
			cmd.Stdin = strings.NewReader(name + "\n")
			_, _ = cmd.CombinedOutput()
		}
		_, _ = docker("volume", "rm", volume)
		_ = os.Remove(filepath.Dir(file))
	})
	out, err := exec.Command(manager, "create", name, "50").CombinedOutput()
	if err == nil || !strings.Contains(string(out), "already exists") {
		t.Fatalf("unclaimed disk must be refused: %v %s", err, out)
	}
	if _, err := docker("volume", "inspect", volume); err != nil {
		t.Fatal("existing disk was removed")
	}
}

func TestRollbackOfFirstDiskAllowsRetry(t *testing.T) {
	image := os.Getenv("HORNHOOF_TEST_IMAGE")
	if image == "" {
		t.Skip("requires a disposable release image")
	}
	name := fmt.Sprintf("qa-rollback-%x", time.Now().UnixNano())
	file := filepath.Join(t.TempDir(), "compose.yaml")
	lim := limits{"1", 128}
	port, err := availablePort(nil)
	if err != nil {
		t.Fatal(err)
	}
	prev := renderCompose(name, "", image, port, 50, 0, lim)
	candidate := renderCompose(name, "", image, port, 50, 1, lim)
	if err = checkDiskVolume(name, false); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if e := compose(name, file, "down"); e != nil {
			t.Error(e)
		}
		if e := removeOwnedResource("hh-v2-"+name, "volume", "data"); e != nil {
			t.Error(e)
		}
	})
	if err = writeFile(file, []byte(candidate)); err != nil {
		t.Fatal(err)
	}
	if err = compose(name, file, "create"); err != nil {
		t.Fatal(err)
	}
	if err = checkDiskVolume(name, true); err != nil {
		t.Fatal(err)
	}
	if err = rollbackProject(name, file, []byte(prev), port, false, true); err != nil {
		t.Fatal(err)
	}
	if err = checkDiskVolume(name, false); err != nil {
		t.Fatalf("upgrade cannot retry: %v", err)
	}
}
