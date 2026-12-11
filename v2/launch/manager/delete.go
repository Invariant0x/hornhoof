package main

import (
	"bufio"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"
)

// EOF, including a truncated line, cancels the operation.
func confirmedName(input io.Reader, name string) bool {
	r, ok := input.(*bufio.Reader)
	if !ok {
		r = bufio.NewReader(input)
	}
	line, err := r.ReadString('\n')
	return err == nil && strings.TrimSuffix(strings.TrimSuffix(line, "\n"), "\r") == name
}

func deleteMembers(group string) ([]string, error) {
	raw, err := docker("ps", "-aq", "--no-trunc", "--filter", "label=com.docker.compose.project="+group)
	members := strings.Fields(raw)
	sort.Strings(members)
	return members, err
}

func deleteProject(p project) error {
	group := "hh-v2-" + p.name
	if p.legacy != nil {
		group = p.legacy.project
	}
	members, err := deleteMembers(group)
	if err != nil {
		return err
	}
	if (p.id != "" && !slices.Contains(members, p.id)) || (p.id == "" && len(members) != 0) || (p.legacy == nil && len(members) > 1) {
		return fmt.Errorf("project membership changed; select it again")
	}

	if p.legacy != nil {
		fmt.Printf("Remove the local Compose installation %q (containers and project network)? Its data volumes and installation files will be kept.\n", p.name)
	} else {
		fmt.Printf("Delete project %q, its local container, network, configuration and saved project data?\n", p.name)
	}
	fmt.Printf("Type %s to delete, or press Enter to cancel: ", p.name)
	if !confirmedName(input, p.name) {
		fmt.Println("Deletion cancelled.")
		return nil
	}

	file := ""
	if p.legacy == nil {
		file, err = configPath(p.name)
		if err != nil {
			return err
		}
		unlock, e := lockProject(configLockPath(file))
		if e != nil {
			return fmt.Errorf("project configuration is busy: %w", e)
		}
		defer unlock()
		// A sign-in holds this key until its temporary container has been removed.
		// Holding the configuration lock here prevents a new sign-in racing deletion.
		if _, e := os.Stat(planKeyFile(file)); e == nil {
			release, e := lockProject(planKeyFile(file))
			if e != nil {
				return fmt.Errorf("finish or cancel the subscription sign-in first: %w", e)
			}
			release()
		} else if !os.IsNotExist(e) {
			return e
		}

	}
	now, err := deleteMembers(group)
	if err != nil {
		return err
	}
	if !slices.Equal(now, members) {
		return fmt.Errorf("project membership changed; select it again")
	}
	if p.legacy != nil {
		err = legacyCompose(p.legacy, []string{"down"})
	} else {
		if err = releasePublicAddress(p); err != nil {
			return err
		}
		err = removeManaged(p, group)

		if err == nil {
			err = removeConfig(file)
		}
		if err == nil {
			cleanImage(p.image)
		}
	}
	if err == nil {
		fmt.Printf("Deleted %s.\n", p.name)
	}
	return err
}

// Release the name before deleting its only saved credential, including on a stopped project.
func releasePublicAddress(p project) error {
	if !p.publicAccess {
		return nil
	}
	if p.state != "running" {
		if _, err := docker("start", p.id); err != nil {
			return err
		}
		defer docker("stop", p.id)
	}
	if err := waitReady(p.port); err != nil {
		return err
	}
	_, err := docker("exec", p.id, "/hornhoof", "release-link")
	return err
}
func removeConfig(file string) error {
	// Earlier releases kept the lock beside compose.yaml.
	for _, p := range []string{planKeyFile(file), file + ".lock", file} {
		if err := os.Remove(p); err != nil && !os.IsNotExist(err) {
			return err
		}
	}
	dir := filepath.Dir(file)
	entries, err := os.ReadDir(dir)
	if err != nil {
		return err
	}
	if len(entries) == 0 {
		return os.Remove(dir)
	}
	return nil
}

// Docker refuses to remove a network or volume used by another container.
func removeManaged(p project, group string) error {
	if p.id != "" {
		if _, err := docker("container", "rm", "--force", p.id); err != nil {
			return err
		}
	}
	if err := removeOwnedResource(group, "network", "default"); err != nil {
		return err
	}
	return removeOwnedResource(group, "volume", "data")
}

func removeOwnedResource(group, kind, key string) error {
	names, err := docker(kind, "ls", "--filter", "label=com.docker.compose.project="+group, "--filter", "label=com.docker.compose."+kind+"="+key, "--format", "{{.Name}}")
	if err != nil {
		return err
	}
	expected := group + "_" + key
	if slices.Contains(strings.Fields(names), expected) {
		_, err = docker(kind, "rm", expected)
	}
	return err
}

// A failed teardown can leave the owned configuration after the container has gone.
func pendingDeletion(name string) (*project, error) {
	if !validName(name) {
		return nil, nil
	}
	file, err := configPath(name)
	if err != nil {
		return nil, err
	}
	data, err := os.ReadFile(file)
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if !strings.Contains(string(data), "\n    container_name: \""+prefix+name+"\"\n") ||
		!strings.Contains(string(data), "\n      "+projectLabel+": \""+name+"\"\n") {
		return nil, nil
	}
	p := &project{name: name}
	for _, line := range strings.Split(string(data), "\n") {
		if strings.HasPrefix(line, "    image: ") {
			p.image = strings.Trim(strings.TrimSpace(strings.TrimPrefix(line, "    image: ")), "\"")
			break
		}
	}
	return p, nil
}
