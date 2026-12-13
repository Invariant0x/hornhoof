package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type connectionStatus struct {
	BrowserLogin, AgentModels bool
	Connected, Pending        []string
	Instance                  string
}

func projectConnections(port int) (connectionStatus, error) {
	var state connectionStatus
	res, err := localHTTP.Get(localURL(port) + "api/plans")
	if err != nil {
		return state, err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 || json.NewDecoder(res.Body).Decode(&state) != nil {
		return state, fmt.Errorf("could not read model connections")
	}
	return state, nil
}

func readsQuota(id string) bool {
	return plan.ProviderID(id) == "codex" || plan.LoginMethod(id) == plan.ConsoleLogin
}

func restoreAgentModels(p project) error {
	state, err := projectConnections(p.port)
	if err != nil {
		return err
	}
	if !state.AgentModels {
		return nil
	}
	var errs []error
	for _, id := range state.Connected {
		if plan.LoginMethod(id) != plan.ModelLogin && !readsQuota(id) {
			continue
		}
		if err := restoreAgentModel(p, id, state.Instance); err != nil {
			if readsQuota(id) {
				continue
			}
			errs = append(errs, fmt.Errorf("%s: %w", id, err))
		}
	}
	return errors.Join(errs...)
}

// Only the opened connection travels over the container's stdin.
func restoreAgentModel(p project, id, instance string) error {
	if !instanceID.MatchString(instance) {
		return fmt.Errorf("invalid project instance")
	}
	grant, err := docker("exec", p.id, "/hornhoof", "plan-grant", id, instance)
	if err != nil {
		return err
	}
	file, err := configPath(p.name)
	if err != nil {
		return err
	}
	key, err := os.ReadFile(planKeyFile(file))
	if err != nil {
		return err
	}
	v := planVault{localURL(p.port) + "api/plan-profile/" + id, strings.TrimSpace(grant), plan.ScopedKey(key, plan.ProviderID(id))}
	ctx := context.Background()
	if readsQuota(id) {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, 25*time.Second)
		defer cancel()
	}
	archive, digest, err := v.load(ctx)
	if err != nil {
		return err
	}
	cmd := engineCommand(ctx, "docker", "exec", "-i", p.id, "/hornhoof", "agent-unlock", id, instance, fmt.Sprintf("%x", digest))
	cmd.Stdin = bytes.NewReader(archive)
	return cmd.Run()
}
