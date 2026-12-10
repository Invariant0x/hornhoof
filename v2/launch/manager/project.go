package main

import (
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

// Values interpolated here are validated project names, release hashes and numeric limits.
const composeFile = `services:
  app:
    image: "%s"
    pull_policy: never
    container_name: "%s"
    labels:
      org.hornhoof.launch.project: "%s"
      org.hornhoof.launch.percent: "%d"
    ports: ["127.0.0.1:%d:8080"]
    cpus: "%s"
    mem_limit: "%dm"
    memswap_limit: "%dm"
    pids_limit: 64
    user: "65532:65532"
    read_only: true
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    restart: unless-stopped
    logging:
      options: {max-size: "1m", max-file: "2"}
`

func configPath(name string) (string, error) {
	dir, err := os.UserConfigDir()
	if err != nil {
		return "", err
	}
	dir = filepath.Join(dir, "Hornhoof", "projects", name)
	if err = os.MkdirAll(dir, 0700); err != nil {
		return "", err
	}
	return filepath.Join(dir, "compose.yaml"), nil
}
func localURL(port int) string { return fmt.Sprintf("http://127.0.0.1:%d/", port) }

var localHTTP = &http.Client{Timeout: time.Second, Transport: &http.Transport{Proxy: nil}, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

func healthy(port int) bool {
	res, err := localHTTP.Get(localURL(port) + "api/health")
	if err != nil {
		return false
	}
	defer res.Body.Close()
	b, _ := io.ReadAll(io.LimitReader(res.Body, 120))
	return res.StatusCode == 200 && strings.HasPrefix(string(b), "Hornhoof V2 ")
}
func waitReady(port int) error {
	for i := 0; i < 60; i++ {
		if healthy(port) {
			return nil
		}
		time.Sleep(300 * time.Millisecond)
	}
	return fmt.Errorf("Hornhoof did not answer at %s", localURL(port))
}
func openProject(port int) {
	url := localURL(port)
	fmt.Println("Open:", url)
	var cmd *exec.Cmd
	switch {
	case runtime.GOOS == "darwin":
		cmd = exec.Command("open", url)
	case runtime.GOOS == "windows" || os.Getenv("WSL_DISTRO_NAME") != "":
		cmd = exec.Command("rundll32.exe", "url.dll,FileProtocolHandler", url)
	case os.Getenv("DISPLAY") != "" || os.Getenv("WAYLAND_DISPLAY") != "":
		cmd = exec.Command("xdg-open", url)
	default:
		return
	}
	if err := cmd.Start(); err == nil {
		_ = cmd.Process.Release()
	}
}
func setProject(name string, old *project, existing []project, percent int, c capacity, upgrade bool) error {
	limits, err := makeLimits(c.cpus, c.memory, percent)
	if err != nil {
		return err
	}
	if !validName(name) {
		return fmt.Errorf("invalid project name")
	}
	file, err := configPath(name)
	if err != nil {
		return err
	}
	unlock, err := lockProject(file + ".lock")
	if err != nil {
		return fmt.Errorf("project %s is busy or its configuration is inaccessible: %w", name, err)
	}
	defer unlock()
	members, err := docker("ps", "-aq", "--no-trunc", "--filter", "label=com.docker.compose.project=hh-v2-"+name)
	if err != nil {
		return err
	}
	if (old == nil && members != "") || (old != nil && members != old.id) {
		return fmt.Errorf("project %s changed or its Compose name is in use; run list again", name)
	}
	port := 0
	if old == nil {
		hasManaged := false
		for _, project := range existing {
			if project.legacy == nil {
				hasManaged = true
				break
			}
		}
		if !hasManaged && healthy(18472) {
			return fmt.Errorf("an earlier Hornhoof is running directly. Press Ctrl+C in its terminal and run this command again")
		}
		port, err = availablePort(existing)
		if err != nil {
			return err
		}
	} else {
		port = old.port
	}
	tag := ""
	if old != nil && !upgrade {
		tag = old.image
	} else {
		tag, err = installImage(c.digest)
		if err != nil {
			return err
		}
	}
	previous, err := os.ReadFile(file)
	if err != nil && !os.IsNotExist(err) {
		return err
	}
	if old != nil && previous == nil {
		return fmt.Errorf("missing project configuration: %s", file)
	}
	data := fmt.Sprintf(composeFile, tag, prefix+name, name, percent, port, limits.cpu, limits.mib, limits.mib)
	if err = writeFile(file, []byte(data)); err != nil {
		return err
	}
	start := old == nil || old.state == "running" || old.state == "restarting"
	apply := func() error {
		if start {
			if e := compose(name, file, "up", "-d"); e != nil {
				return e
			}
			return waitReady(port)
		}
		return compose(name, file, "create")
	}
	if err = apply(); err != nil {
		if old == nil {
			if e := compose(name, file, "down"); e != nil {
				return fmt.Errorf("%w; cleanup: %v", err, e)
			}
		}
		if previous != nil {
			if e := writeFile(file, previous); e != nil {
				return fmt.Errorf("%w; could not restore configuration: %v", err, e)
			}
			if old != nil {
				if e := apply(); e != nil {
					return fmt.Errorf("%w; rollback: %v", err, e)
				}
			}
		} else if e := os.Remove(file); e != nil && !os.IsNotExist(e) {
			return fmt.Errorf("%w; cleanup: %v", err, e)
		}
		cleanImage(tag)
		return err
	}
	if old != nil && old.image != tag {
		cleanImage(old.image)
	}
	fmt.Printf("%s: %d%% of Docker capacity (%s CPUs, %d MiB).\n", name, percent, limits.cpu, limits.mib)
	if old == nil {
		openProject(port)
	}
	fmt.Println("Stop:", dockerHint("stop", name))
	fmt.Println("Restart:", dockerHint("restart", name))
	return nil
}
func dockerHint(action, name string) string {
	bin := "docker"
	if os.Getenv("HORNHOOF_DOCKER_SUDO") == "1" {
		bin = "sudo docker"
	}
	return bin + " " + action + " " + prefix + name
}
