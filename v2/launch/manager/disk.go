package main

import (
	"fmt"
	"strconv"
	"strings"
)

const diskLabel = "org.hornhoof.launch.disk-gib"

func diskSize(choice string) (int, error) {
	if choice == "" {
		return 20, nil
	}
	n, err := strconv.Atoi(choice)
	if err != nil || n < 1 || n > 4096 {
		return 0, fmt.Errorf("enter a whole number from 1 to 4096 GiB")
	}
	return n, nil
}

func checkDiskVolume(name string, existing bool) error {
	group := "hh-v2-" + name
	volume := group + "_data"
	found, e := docker("volume", "ls", "--filter", "name=^"+volume+"$", "--format", "{{.Name}}")
	if e != nil {
		return e
	}
	if strings.TrimSpace(found) == "" {
		if existing {
			return fmt.Errorf("saved disk for %s is missing", name)
		}
		return nil
	}
	if !existing {
		return fmt.Errorf("a disk named %s already exists; its contents were preserved", volume)
	}
	labels, e := docker("volume", "inspect", "-f", `{{index .Labels "com.docker.compose.project"}} {{index .Labels "com.docker.compose.volume"}}`, volume)
	if e != nil {
		return e
	}
	if labels != group+" data" {
		return fmt.Errorf("disk ownership differs from project %s", name)
	}
	return nil
}
