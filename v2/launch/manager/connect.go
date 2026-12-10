package main

import (
	"bytes"
	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/signal"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

// Multi-architecture digest of the Hornhoof 0.47.1 node containing its personal-plan adapters.
const planRunner = "ghcr.io/invariant0x/hornhoof-node@sha256:f6409d20e375990666cab72e949f505458ed21b57f20d4c5344bfeb7eefd2bf9"

//go:embed plan-login.mjs
var planLogin string

var instanceID = regexp.MustCompile(`^[a-f0-9]{24}$`)

func connectPlan(ps []project, args []string) error {
	fresh := len(args) == 4 && args[3] == "--sign-in-again"
	if (len(args) != 3 && !fresh) || !plan.Valid(args[1]) || !instanceID.MatchString(args[2]) {
		return fmt.Errorf("use the sign-in command shown in the subscription step")
	}
	port, err := strconv.Atoi(args[0])
	if err != nil {
		return fmt.Errorf("invalid project port")
	}
	for _, p := range ps {
		if p.port != port {
			continue
		}
		if p.state != "running" {
			return fmt.Errorf("start %s and reopen the subscription step", p.name)
		}
		grant, err := docker("exec", p.id, "/hornhoof", "plan-grant", args[1], args[2])
		if err != nil {
			return err
		}
		key, release, err := profileKey(p, args[1])
		if err != nil {
			return err
		}
		defer release()
		res, err := localHTTP.Get(localURL(port) + "api/plans")
		if err != nil {
			return err
		}
		defer res.Body.Close()
		var state struct {
			BrowserLogin bool
			Connected    []string
			Pending      []string
		}
		if res.StatusCode != 200 || json.NewDecoder(res.Body).Decode(&state) != nil {
			return fmt.Errorf("could not read model connections")
		}
		if state.BrowserLogin {
			if args[1] != "claude" && args[1] != "antigravity" {
				return fmt.Errorf("connect this model in the wizard at %s", localURL(port))
			}
			vault := planVault{url: localURL(port) + "api/plan-profile/" + args[1], grant: grant, key: key}
			flag, mode := "-it", "console-login"
			var stdin io.Reader = os.Stdin
			if !fresh && (slices.Contains(state.Connected, args[1]) || slices.Contains(state.Pending, args[1])) {
				archive, err := vault.load(context.Background())
				if err != nil {
					return err
				}
				if len(archive) == 0 {
					return fmt.Errorf("saved sign-in is unavailable")
				}
				flag, mode, stdin = "-i", "console-check", bytes.NewReader(archive)
			}
			vault.progress("connecting")
			cmd := engineCommand(context.Background(), "docker", "exec", flag, p.id, "/hornhoof", mode, args[1], args[2])
			cmd.Stdin, cmd.Stdout, cmd.Stderr = stdin, os.Stdout, os.Stderr
			if err := cmd.Run(); err != nil {
				vault.progress("failed")
				return err
			}
			return nil
		}
		return runPlanLogin(p, args[1], key, grant, planRunner, planLogin, true, fresh)
	}
	return fmt.Errorf("this Docker engine does not host the selected project")
}

// The helper has no access to the Docker socket, project disk, management grant or machine key.
func runPlanLogin(p project, provider string, key []byte, grant, image, script string, interactive, fresh bool) (result error) {
	session, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	ctx, cancel := context.WithTimeout(session, 30*time.Minute)
	defer cancel()
	host := planVault{url: localURL(p.port) + "api/plan-profile/" + provider, grant: grant, key: key}
	host.progress("connecting")
	defer func() {
		if result != nil {
			host.progress("failed")
		}
	}()
	var archive []byte
	var err error
	if !fresh {
		archive, err = host.load(ctx)
		if err != nil {
			return err
		}
	}
	memory := fmt.Sprintf("%dm", min(p.memory, 2048))
	fmt.Println("Preparing the Hornhoof sign-in program on this machine. The first use may download its Docker image.")
	args := []string{"run", "--rm", "-d", "--init", "--name", p.id[:12] + "-hornhoof-signin", "--log-driver", "none", "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--pids-limit", "128",
		"--memory", memory, "--memory-swap", memory, "--cpus", strconv.FormatFloat(min(p.cpu, 2), 'f', 3, 64),
		"--tmpfs", "/data:rw,exec,nosuid,nodev,mode=0700,uid=1000,gid=1000,size=" + memory, "--tmpfs", "/tmp:rw,exec,nosuid,nodev,mode=1777,size=256m",
		"--user", "1000:1000", "-e", "HOME=/data/home", "-e", "npm_config_cache=/tmp/npm-cache", "--entrypoint", "node", image, "-e", "setTimeout(()=>{},30*60*1000)"}
	var idBuf bytes.Buffer
	start := engineCommand(ctx, "docker", args...)
	start.Stdout = &idBuf
	start.Stderr = os.Stderr
	if err = start.Run(); err != nil {
		return err
	}
	id := strings.TrimSpace(idBuf.String())
	defer func() {
		if _, e := docker("rm", "-f", id); e != nil {
			remaining, check := docker("ps", "-aq", "--filter", "id="+id)
			if check != nil || remaining != "" {
				result = errors.Join(result, fmt.Errorf("could not remove the temporary sign-in container %s: %w", id[:12], e))
			}
		}
	}()
	if _, err = docker("exec", id, "mkdir", "-p", "/data/home"); err != nil {
		return err
	}
	if len(archive) > 0 {
		restore := engineCommand(ctx, "docker", "exec", "-i", id, "tar", "-xzf", "-", "--no-same-owner", "--no-same-permissions", "-C", "/data/home")
		restore.Stdin = bytes.NewReader(archive)
		if err = restore.Run(); err != nil {
			return fmt.Errorf("could not restore the saved sign-in: %w", err)
		}
	}
	args = []string{"exec", "-i"}
	if interactive {
		args = append(args, "-t")
	}
	cmd := engineCommand(ctx, "docker", append(args, id, "node", "--input-type=module", "-e", script, provider)...)
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	if err = cmd.Run(); err != nil {
		return fmt.Errorf("subscription was not saved: %w", err)
	}
	archive, err = exportProfile(ctx, id)
	if err != nil {
		return err
	}
	if err = host.save(ctx, archive); err != nil {
		return err
	}
	fmt.Println("Connection verified and saved. Return to Hornhoof.")
	return nil
}

func exportProfile(ctx context.Context, id string) ([]byte, error) {
	backup := engineCommand(ctx, "docker", "exec", id, "tar", "-czf", "-", "--exclude=./.cache", "--exclude=./.npm", "-C", "/data/home", ".")
	output, err := backup.StdoutPipe()
	if err != nil {
		return nil, err
	}
	if err = backup.Start(); err != nil {
		return nil, err
	}
	archive, err := io.ReadAll(io.LimitReader(output, plan.MaxProfile))
	output.Close()
	waitErr := backup.Wait()
	if err != nil || waitErr != nil || int64(len(archive))+plan.EnvelopeSize > plan.MaxProfile {
		return nil, fmt.Errorf("could not export the sign-in within the project profile limit")
	}
	return archive, nil
}
