package main

import (
	"encoding/json"
	"fmt"
	"os"
	"sort"
	"strconv"
	"strings"
)

// Existing Compose installations are discovered through their official front image.
type legacyConfig struct{ project, files, directory string }

func legacyProjects() ([]project, error) {
	ids, err := docker("ps", "-aq", "--filter", "label=com.docker.compose.service=front")
	if err != nil || ids == "" {
		return nil, err
	}
	raw, err := docker(append([]string{"container", "inspect"}, strings.Fields(ids)...)...)
	if err != nil {
		return nil, err
	}
	var rows []inspected
	if err = json.Unmarshal([]byte(raw), &rows); err != nil {
		return nil, err
	}
	var found []project
	for _, row := range rows {
		image := row.Config.Image
		if !strings.HasPrefix(image, "ghcr.io/invariant0x/hornhoof:") && !strings.HasPrefix(image, "ghcr.io/invariant0x/hornhoof@") {
			continue
		}
		labels := row.Config.Labels
		group := labels["com.docker.compose.project"]
		ports := row.HostConfig.PortBindings["8080/tcp"]
		if group == "" || len(ports) != 1 {
			continue
		}
		port, err := strconv.Atoi(ports[0].HostPort)
		if err != nil {
			continue
		}
		found = append(found, project{name: "compose/" + group, id: row.ID, port: port, state: row.State.Status, legacy: &legacyConfig{group, labels["com.docker.compose.project.config_files"], labels["com.docker.compose.project.working_dir"]}})
	}
	sort.Slice(found, func(i, j int) bool { return found[i].name < found[j].name })
	return found, nil
}
func legacyAction(p project, action string) error {
	if action == "open" {
		if p.state != "running" {
			return fmt.Errorf("start %s first", p.name)
		}
		openProject(p.port)
		return nil
	}
	if action != "start" && action != "stop" && action != "restart" {
		return fmt.Errorf("supported Compose actions: open, start, stop, restart")
	}
	c := p.legacy
	args := []string{action}
	// Start only existing long-running services; a one-time database migration is outside this operation.
	names, err := docker("ps", "-a", "--filter", "label=com.docker.compose.project="+c.project, "--format", `{{.Label "com.docker.compose.service"}}`)
	if err != nil {
		return err
	}
	count := 0
	for _, svc := range strings.Fields(names) {
		switch svc {
		case "db", "keeper", "app", "front", "node", "updater":
			args = append(args, svc)
			count++
		}
	}
	if count == 0 {
		return fmt.Errorf("no installed services for %s", p.name)
	}
	err = legacyCompose(c, args)
	if err == nil {
		fmt.Printf("%s: %s completed.\n", p.name, action)
	}
	return err
}

func legacyCompose(c *legacyConfig, actions []string) error {
	args := []string{"-p", c.project, "--project-directory", c.directory}
	for _, file := range strings.Split(c.files, ",") {
		if _, err := os.Stat(file); err != nil {
			return fmt.Errorf("this machine cannot read the project's Compose file: %s", file)
		}
		args = append(args, "-f", file)
	}

	args = append(args, actions...)
	if os.Getenv("HORNHOOF_STANDALONE_COMPOSE") == "1" {
		_, err := command("docker-compose", args...)
		return err
	}
	_, err := docker(append([]string{"compose"}, args...)...)
	return err
}
