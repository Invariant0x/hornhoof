package main

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"
)

const projectLabel = "org.hornhoof.launch.project"
const profileLabel = "org.hornhoof.launch.percent"
const imageLabel = "org.hornhoof.launch.rootfs"
const prefix = "hornhoof-v2-"

var projectPattern = regexp.MustCompile(`^[a-z0-9][a-z0-9-]{0,31}$`)

func validName(name string) bool { return projectPattern.MatchString(name) }

func engineCommand(ctx context.Context, program string, args ...string) *exec.Cmd {
	if os.Getenv("HORNHOOF_DOCKER_SUDO") == "1" {
		return exec.CommandContext(ctx, "sudo", append([]string{program}, args...)...)
	}
	return exec.CommandContext(ctx, program, args...)
}

func command(program string, args ...string) (string, error) {
	out, err := engineCommand(context.Background(), program, args...).Output()
	if exit, ok := err.(*exec.ExitError); ok {
		return "", fmt.Errorf("%s: %s", program, strings.TrimSpace(string(exit.Stderr)))
	}
	return strings.TrimSpace(string(out)), err
}
func docker(args ...string) (string, error) { return command("docker", args...) }
func compose(name, file string, args ...string) error {
	options := append([]string{"-p", "hh-v2-" + name, "-f", file}, args...)
	if os.Getenv("HORNHOOF_STANDALONE_COMPOSE") == "1" {
		_, err := command("docker-compose", options...)
		return err
	}
	_, err := docker(append([]string{"compose"}, options...)...)
	return err
}

type capacity struct {
	cpus   int
	memory int64
	arch   string
}
type limits struct {
	cpu string
	mib int64
}

func dockerCapacity() (capacity, error) {
	var c capacity
	out, err := docker("info", "--format", "{{.OSType}} {{.Architecture}} {{.NCPU}} {{.MemTotal}}")
	if err != nil {
		return c, err
	}
	var system, arch string
	if _, err = fmt.Sscan(out, &system, &arch, &c.cpus, &c.memory); err != nil {
		return c, err
	}
	if system != "linux" {
		return c, fmt.Errorf("switch Docker to Linux containers")
	}
	switch arch {
	case "arm64", "aarch64":
		c.arch = "arm64"
	case "amd64", "x86_64":
		c.arch = "amd64"
	default:
		return c, fmt.Errorf("unsupported Docker architecture %s", arch)
	}
	return c, nil
}
func makeLimits(cpus int, memory int64, percent int) (limits, error) {
	if percent != 50 && percent != 75 && percent != 100 {
		return limits{}, fmt.Errorf("choose 50, 75 or 100 percent")
	}
	m := memory * int64(percent) / 100 / (1 << 20)
	if cpus < 1 || m < 6 {
		return limits{}, fmt.Errorf("Docker reported insufficient CPU or memory")
	}
	return limits{fmt.Sprintf("%.3f", float64(cpus*percent)/100), m}, nil
}

type project struct {
	publicAccess                    bool
	name, id, state, image, display string
	percent, port, disk             int
	memory                          int64
	cpu                             float64
	legacy                          *legacyConfig
}
type inspected struct {
	ID     string
	Name   string
	Config struct {
		Image  string
		Env    []string
		Labels map[string]string
	}
	State      struct{ Status string }
	HostConfig struct {
		Memory, NanoCpus int64
		PortBindings     map[string][]struct{ HostPort string }
	}
}

func projects() ([]project, error) {
	ids, err := docker("ps", "-a", "-q", "--filter", "label="+projectLabel)
	if err != nil || ids == "" {
		return nil, err
	}
	raw, err := docker(append([]string{"container", "inspect"}, strings.Fields(ids)...)...)
	if err != nil {
		return nil, err
	}
	var records []inspected
	if err = json.Unmarshal([]byte(raw), &records); err != nil {
		return nil, err
	}
	var found []project
	for _, r := range records {
		n := r.Config.Labels[projectLabel]
		if !validName(n) || r.Name != "/"+prefix+n || r.Config.Labels["com.docker.compose.project"] != "hh-v2-"+n {
			continue
		}
		ports := r.HostConfig.PortBindings["8080/tcp"]
		if len(ports) != 1 {
			return nil, fmt.Errorf("invalid port configuration on %s", n)
		}
		port, err := strconv.Atoi(ports[0].HostPort)
		if err != nil {
			return nil, err
		}
		percent, err := strconv.Atoi(r.Config.Labels[profileLabel])
		if err != nil {
			return nil, err
		}
		size := 0
		if v := r.Config.Labels[diskLabel]; v != "" {
			size, err = diskSize(v)
			if err != nil {
				return nil, fmt.Errorf("invalid disk size on %s: %w", n, err)
			}
		}
		var display string
		var publicAccess bool
		for _, setting := range r.Config.Env {
			if strings.HasPrefix(setting, "HORNHOOF_LINK_WRAP_KEY=") {
				publicAccess = true
			}
			if v, ok := strings.CutPrefix(setting, "HORNHOOF_PROJECT_NAME="); ok {
				display = v
			}
		}
		found = append(found, project{publicAccess: publicAccess, display: display, name: n, id: r.ID, state: r.State.Status, image: r.Config.Image, percent: percent, port: port, disk: size, memory: r.HostConfig.Memory >> 20, cpu: float64(r.HostConfig.NanoCpus) / 1e9})
	}
	sort.Slice(found, func(i, j int) bool { return found[i].name < found[j].name })
	return found, nil
}
func availablePort(existing []project) (int, error) {
	reserved := map[int]bool{}
	for _, p := range existing {
		reserved[p.port] = true
	}
	for port := 18472; port < 19472; port++ {
		if reserved[port] {
			continue
		}
		l, e := net.Listen("tcp4", fmt.Sprintf("127.0.0.1:%d", port))
		if e == nil {
			l.Close()
			return port, nil
		}
	}
	return 0, fmt.Errorf("no available local port")
}

const imagePrefix = "hornhoof-local/launch:"

func installImage(digest string) (string, error) {
	if len(digest) != 64 {
		return "", fmt.Errorf("missing release digest")
	}
	tag := imagePrefix + digest
	existing, err := docker("image", "ls", "-q", tag)
	if err != nil {
		return "", err
	}
	if existing != "" {
		label, e := docker("image", "inspect", "-f", `{{index .Config.Labels "`+imageLabel+`"}}`, tag)
		if e != nil || label != digest {
			return "", fmt.Errorf("the local image tag is occupied: %s", tag)
		}
		return tag, nil
	}
	fmt.Println("Downloading Hornhoof...")
	archive, err := os.CreateTemp("", "hornhoof-image-*.tgz")
	if err != nil {
		return "", err
	}
	defer os.Remove(archive.Name())
	client := &http.Client{Timeout: 2 * time.Minute, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	var downloaded bool
	for i := 0; i < 3; i++ {
		if i > 0 {
			time.Sleep(time.Second)
		}
		if _, err = archive.Seek(0, 0); err != nil {
			break
		}
		if err = archive.Truncate(0); err != nil {
			break
		}
		var res *http.Response
		res, err = client.Get("https://hornhoof.org/v2/files/" + digest + ".tgz")
		if err != nil {
			continue
		}
		if res.StatusCode != 200 {
			res.Body.Close()
			err = fmt.Errorf("download returned HTTP %d", res.StatusCode)
			continue
		}
		h := sha256.New()
		_, err = io.Copy(io.MultiWriter(archive, h), io.LimitReader(res.Body, 64<<20))
		res.Body.Close()
		if err == nil && hex.EncodeToString(h.Sum(nil)) == digest {
			downloaded = true
			break
		}
		if err == nil {
			err = fmt.Errorf("download checksum mismatch")
		}
	}
	closeErr := archive.Close()
	if !downloaded {
		return "", fmt.Errorf("could not download Hornhoof: %w", err)
	}
	if closeErr != nil {
		return "", closeErr
	}
	_, err = docker("image", "import", "--change", `ENTRYPOINT ["/hornhoof"]`, "--change", "USER 65532:65532", "--change", "ENV HORNHOOF_REVISION="+digest[:16], "--change", "LABEL "+imageLabel+"="+digest, archive.Name(), tag)
	return tag, err
}

func cleanImage(tag string) {
	if !strings.HasPrefix(tag, imagePrefix) {
		return
	}
	ids, err := docker("ps", "-aq", "--filter", "ancestor="+tag)
	if err != nil || ids != "" {
		return
	}
	digest := strings.TrimPrefix(tag, imagePrefix)
	owned, err := docker("image", "inspect", "-f", `{{index .Config.Labels "`+imageLabel+`"}}`, tag)
	if err == nil && owned == digest {
		_, _ = docker("image", "rm", tag)
	}
}

func writeFile(path string, data []byte) error {
	f, err := os.CreateTemp(filepath.Dir(path), ".compose-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if _, err = f.Write(data); err != nil {
		f.Close()
		return err
	}
	if err = f.Close(); err != nil {
		return err
	}
	return os.Rename(f.Name(), path)
}
