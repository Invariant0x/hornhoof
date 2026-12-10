package main

import (
	"bufio"
	"fmt"
	"os"
	"strconv"
	"strings"
)

var input = bufio.NewReader(os.Stdin)

func ask(prompt string) (string, error) {
	fmt.Print(prompt)
	value, err := input.ReadString('\n')
	if err != nil && strings.TrimSpace(value) == "" {
		return "", fmt.Errorf("no terminal input; use an explicit command (help lists commands)")
	}
	return strings.TrimSpace(value), nil
}
func chooseProfile(c capacity, choice string) (int, error) {
	fmt.Printf("Docker capacity: %d CPUs, %d MiB memory. Choose a maximum for this project.\n", c.cpus, c.memory>>20)
	for i, p := range []int{50, 75, 100} {
		l, err := makeLimits(c.cpus, c.memory, p)
		if err != nil {
			return 0, err
		}
		fmt.Printf("  %d. %d%%   %s CPUs   %d MiB\n", i+1, p, l.cpu, l.mib)
	}
	if choice == "" {
		v, err := ask("Resource profile [1]: ")
		if err != nil {
			return 0, err
		}
		choice = v
	}
	switch strings.TrimSuffix(choice, "%") {
	case "", "1", "50":
		return 50, nil
	case "2", "75":
		return 75, nil
	case "3", "100":
		return 100, nil
	}
	return 0, fmt.Errorf("choose 50, 75 or 100 percent")
}
func showProjects(ps []project) {
	fmt.Println("Hornhoof projects")
	for i, p := range ps {
		if p.percent > 0 {
			fmt.Printf("  %d. %s  %s  %d%%  %.2f CPUs  %d MiB  %s\n", i+1, p.name, p.state, p.percent, p.cpu, p.memory, localURL(p.port))
		} else {
			fmt.Printf("  %d. %s  %s  %s\n", i+1, p.name, p.state, localURL(p.port))
		}
	}
	if len(ps) == 0 {
		fmt.Println("  No projects yet.")
	}
}
func usage() {
	fmt.Println("Hornhoof commands: list | create NAME [50|75|100] | open NAME | start NAME | stop NAME | restart NAME | resources NAME [50|75|100] | update NAME")
}
func run(args []string) error {
	if len(args) == 1 && (args[0] == "--help" || args[0] == "help") {
		usage()
		return nil
	}
	ps, err := projects()
	if err != nil {
		return err
	}
	old, err := legacyProjects()
	if err != nil {
		return err
	}
	ps = append(ps, old...)
	if len(args) == 0 {
		showProjects(ps)
		if len(ps) > 0 {
			v, e := ask("Select a project, N for a new project, or Q to exit: ")
			if e != nil {
				return e
			}
			if strings.EqualFold(v, "q") {
				return nil
			}
			if !strings.EqualFold(v, "n") {
				i, e := strconv.Atoi(v)
				if e != nil || i < 1 || i > len(ps) {
					return fmt.Errorf("invalid project number")
				}
				p := ps[i-1]
				actions := []string{"open", "start", "stop", "restart"}
				if p.percent > 0 {
					actions = append(actions, "resources", "update")
				}
				for n, a := range actions {
					fmt.Printf("  %d. %s\n", n+1, a)
				}
				v, e = ask("Action (Q to exit): ")
				if e != nil {
					return e
				}
				if strings.EqualFold(v, "q") {
					return nil
				}
				index, e := strconv.Atoi(v)
				if e != nil || index < 1 || index > len(actions) {
					return fmt.Errorf("invalid action")
				}
				args = []string{actions[index-1], p.name}
			}
		}
		if len(args) == 0 {
			name, e := ask("New project name [home]: ")
			if e != nil {
				return e
			}
			if name == "" {
				name = "home"
			}
			args = []string{"create", name}
		}
	}
	if len(args) == 1 && args[0] == "list" {
		showProjects(ps)
		return nil
	}
	if len(args) < 2 || len(args) > 3 {
		usage()
		return fmt.Errorf("expected an action and project name")
	}
	action, name := args[0], args[1]
	choice := ""
	if len(args) == 3 {
		if action != "create" && action != "resources" {
			return fmt.Errorf("unexpected resource profile")
		}
		choice = args[2]
	}
	var p *project
	for i := range ps {
		if ps[i].name == name {
			p = &ps[i]
			break
		}
	}
	if action == "create" {
		if p != nil {
			return fmt.Errorf("project %s already exists", name)
		}
		if !validName(name) {
			return fmt.Errorf("use 1 to 32 lowercase letters, digits or hyphens")
		}
		c, e := dockerCapacity()
		if e != nil {
			return e
		}
		pct, e := chooseProfile(c, choice)
		if e != nil {
			return e
		}
		return setProject(name, nil, ps, pct, c, false)
	}
	if p == nil {
		return fmt.Errorf("unknown project %q", name)
	}
	if p.legacy != nil {
		return legacyAction(*p, action)
	}
	switch action {
	case "resources", "update":
		c, e := dockerCapacity()
		if e != nil {
			return e
		}
		pct := p.percent
		if action == "resources" {
			pct, e = chooseProfile(c, choice)
			if e != nil {
				return e
			}
		}
		return setProject(name, p, ps, pct, c, action == "update")
	case "open":
		if p.state != "running" {
			return fmt.Errorf("project %s is %s; start it first", name, p.state)
		}
		if e := waitReady(p.port); e != nil {
			return e
		}
		openProject(p.port)
	case "start", "stop", "restart":
		if _, e := docker(action, p.id); e != nil {
			return e
		}
		if action != "stop" {
			if e := waitReady(p.port); e != nil {
				return e
			}
		}
		fmt.Printf("%s: %s completed.\n", p.name, action)
	default:
		usage()
		return fmt.Errorf("unknown action %q", action)
	}
	return nil
}
func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "Hornhoof:", err)
		os.Exit(1)
	}
}
