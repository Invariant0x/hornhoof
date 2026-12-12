package main

import (
	"encoding/json"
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
// The PID budget includes native client threads and concurrent manager commands.
const composeFile = `services:
  app:
    image: "%s"
    pull_policy: never
    container_name: "%s"
    labels:
      org.hornhoof.launch.project: "%s"
      org.hornhoof.launch.percent: "%d"
%s    ports: ["127.0.0.1:%d:8080"]
    cpus: "%s"
    mem_limit: "%dm"
    memswap_limit: "%dm"
    pids_limit: 256
    user: "65532:65532"
    read_only: true
    tmpfs: ["/tmp:rw,exec,nosuid,nodev,mode=1777,size=768m"]
    extra_hosts: ["host.docker.internal:host-gateway"]
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    restart: unless-stopped
    logging:
      options: {max-size: "1m", max-file: "2"}
`

const diskCompose = `      org.hornhoof.launch.disk-gib: "%d"
    environment:
      HORNHOOF_DISK_BYTES: "%d"
      HORNHOOF_MANAGER_OS: "%s"
%s    volumes: ["data:/data"]
    ulimits:
      fsize: {soft: %d, hard: %d}
`

func configPath(name string) (string, error) {
	dir, err := os.UserConfigDir()
	if err != nil {
		return "", err
	}
	dir = filepath.Join(dir, "Hornhoof", "projects", name)
	return filepath.Join(dir, "compose.yaml"), nil
}
func configLockPath(file string) string {
	return filepath.Join(filepath.Dir(filepath.Dir(file)), ".projects.lock")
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
func setProject(name, display string, old *project, existing []project, percent, diskGiB int, c capacity, upgrade bool) error {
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
	if err = os.MkdirAll(filepath.Dir(configLockPath(file)), 0700); err != nil {
		return err
	}
	unlock, err := lockProject(configLockPath(file))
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
	port, err := projectPort(old, existing)
	if err != nil {
		return err
	}
	if diskGiB > 0 {
		if err := checkDiskVolume(name, old != nil && old.disk > 0); err != nil {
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
	if old == nil && previous != nil {
		return fmt.Errorf("project configuration already exists; inspect %s before creating it again", file)
	}
	tag := ""
	if old != nil && !upgrade {
		tag = old.image
	} else {
		digest, e := releaseDigest(c.arch)
		if e != nil {
			return e
		}
		tag, err = installImage(digest)
		if err != nil {
			return err
		}
	}
	if err = os.MkdirAll(filepath.Dir(file), 0700); err != nil {
		cleanImage(tag)
		return err
	}
	_, keyErr := os.Stat(planKeyFile(file))
	if old == nil && os.IsNotExist(keyErr) {
		defer func() {
			if _, e := os.Stat(file); os.IsNotExist(e) {
				os.Remove(planKeyFile(file))
			}
		}()
	}
	keys, err := projectLaunchKeys(file)
	if err != nil {
		cleanImage(tag)
		return err
	}
	data := renderCompose(name, display, tag, port, percent, diskGiB, limits, keys)
	if err = writeFile(file, []byte(data)); err != nil {
		cleanImage(tag)
		return err
	}
	start := old == nil || old.state == "running" || old.state == "restarting"
	if err = applyProject(name, file, port, start); err != nil {
		if e := rollbackProject(name, file, previous, port, start, old != nil && old.disk == 0 && diskGiB > 0); e != nil {
			return fmt.Errorf("%w; rollback: %v", err, e)
		}
		cleanImage(tag)
		return err
	}

	if old != nil && old.image != tag {
		cleanImage(old.image)
	}
	fmt.Printf("%s: %d%% of Docker capacity (%s CPUs, %d MiB).\n", name, percent, limits.cpu, limits.mib)
	if diskGiB > 0 {
		fmt.Printf("Project disk: %d GiB. Space is used as data is written.\n", diskGiB)
	}
	if old == nil {
		openProject(port)
	}
	fmt.Println("Stop:", dockerHint("stop", name))
	if manager, err := os.Executable(); err == nil {
		quoted := "'" + strings.ReplaceAll(manager, "'", "'\\''") + "'"
		if runtime.GOOS == "windows" {
			quoted = "& '" + strings.ReplaceAll(manager, "'", "''") + "'"
		}
		fmt.Println("Restart:", quoted, "restart", name)
	}
	return nil
}
func projectPort(old *project, existing []project) (int, error) {
	if old != nil {
		return old.port, nil
	}
	for _, p := range existing {
		if p.legacy == nil {
			return availablePort(existing)
		}
	}
	if healthy(18472) {
		return 0, fmt.Errorf("an earlier Hornhoof is running directly. Press Ctrl+C in its terminal and run this command again")
	}
	return availablePort(existing)
}
func composeValue(s string) string {
	quoted, _ := json.Marshal(strings.ReplaceAll(s, "$", "$$"))
	return string(quoted)
}

func renderCompose(name, display, tag string, port, percent, diskGiB int, limits limits, browserKeys ...launchKeys) string {
	diskSettings := ""
	if diskGiB > 0 {
		size := int64(diskGiB) << 30
		nameSetting := ""
		if display != "" {
			nameSetting = "      HORNHOOF_PROJECT_NAME: " + composeValue(display) + "\n"
		}
		if host, err := os.Hostname(); err == nil {
			nameSetting += "      HORNHOOF_MANAGER_HOST: " + composeValue(host) + "\n"
		}
		if len(browserKeys) > 0 {
			nameSetting += "      HORNHOOF_LINK_WRAP_KEY: " + browserKeys[0].link + "\n"
			nameSetting += "      HORNHOOF_PROFILE_PUBLIC_KEYS: '" + browserKeys[0].profiles + "'\n"
		}
		diskSettings = fmt.Sprintf(diskCompose, diskGiB, size, runtime.GOOS, nameSetting, size, size)
	}
	data := fmt.Sprintf(composeFile, tag, prefix+name, name, percent, diskSettings, port, limits.cpu, limits.mib, limits.mib)
	if diskGiB > 0 {
		data += "volumes:\n  data: {}\n"
	}
	return data
}
func applyProject(name, file string, port int, start bool) error {
	if !start {
		return compose(name, file, "create")
	}
	if err := compose(name, file, "up", "-d"); err != nil {
		return err
	}
	return waitReady(port)
}
func rollbackProject(name, file string, previous []byte, port int, start, addedDisk bool) error {
	if previous != nil {
		if err := writeFile(file, previous); err != nil {
			return err
		}
		if err := applyProject(name, file, port, start); err != nil {
			return err
		}
		if addedDisk {
			return removeOwnedResource("hh-v2-"+name, "volume", "data")
		}
		return nil
	}
	if err := compose(name, file, "down"); err != nil {
		return err
	}
	if err := removeManaged(project{}, "hh-v2-"+name); err != nil {
		return err
	}
	if err := os.Remove(file); err != nil {
		return err
	}
	return removeConfig(file)
}

func dockerHint(action, name string) string {
	bin := "docker"
	if os.Getenv("HORNHOOF_DOCKER_SUDO") == "1" {
		bin = "sudo docker"
	}
	return bin + " " + action + " " + prefix + name
}
