package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

// Decryption stays with the Docker owner. Only the opened connection travels over the container's stdin.
func restoreAgentModels(p project) error {
	res, err := localHTTP.Get(localURL(p.port) + "api/plans")
	if err != nil {
		return err
	}
	defer res.Body.Close()
	var state struct {
		AgentModels bool
		Connected   []string
		Instance    string
	}
	if res.StatusCode != 200 || json.NewDecoder(res.Body).Decode(&state) != nil {
		return fmt.Errorf("could not read saved connections")
	}
	if !state.AgentModels {
		return nil
	}
	for _, id := range state.Connected {
		if id != plan.LocalModel && id != plan.CustomAPI && id != "glm" {
			continue
		}
		if err := restoreAgentModel(p, id, state.Instance); err != nil {
			return err
		}
	}
	return nil
}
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
	v := planVault{localURL(p.port) + "api/plan-profile/" + id, strings.TrimSpace(grant), plan.ScopedKey(key, id)}
	ctx := context.Background()
	response, err := v.request(ctx, http.MethodGet, nil)
	if err != nil {
		return err
	}
	defer response.Body.Close()
	archive, digest, err := v.openResponse(response)
	if err != nil {
		return err
	}
	cmd := engineCommand(ctx, "docker", "exec", "-i", p.id, "/hornhoof", "agent-unlock", id, instance, fmt.Sprintf("%x", digest))
	cmd.Stdin = bytes.NewReader(archive)
	return cmd.Run()
}
