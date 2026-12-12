package main

import (
	"bufio"
	"crypto/sha256"
	"errors"
	"fmt"
	"os"
	"sort"
	"strconv"
	"strings"
	"unicode/utf8"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/companyname"
)

var input = bufio.NewReader(os.Stdin)
var errNoInput = errors.New("no terminal input; use an explicit command (help lists commands)")

func ask(prompt string) (string, error) {
	fmt.Print(prompt)
	value, err := input.ReadString('\n')
	if err != nil {
		return "", errNoInput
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
	switch choice {
	case "", "1", "50", "50%":
		return 50, nil
	case "2", "75", "75%":
		return 75, nil
	case "3", "100", "100%":
		return 100, nil
	}
	return 0, fmt.Errorf("choose 50, 75 or 100 percent")
}

func showProjects(ps []project) {
	fmt.Println("\nHornhoof projects")
	if len(ps) == 0 {
		fmt.Println("  No projects yet.")
		return
	}
	const row = "  %-4s%-26s  %-11s  %s\n"
	fmt.Printf(row, "#", "Project", "Status", "Added")
	for i, p := range ps {
		fmt.Println("  " + strings.Repeat("-", 68))
		label := p.display
		if label == "" {
			label = p.name
		}
		index := strconv.Itoa(i+1) + "."
		if utf8.RuneCountInString(label) > 26 {
			fmt.Printf("  %-4s%s\n", index, label)
			index, label = "", ""
		}
		date := "-"
		if !p.added.IsZero() {
			date = p.added.Local().Format("2006-01-02 15:04")
		}
		fmt.Printf(row, index, label, p.state, date)
		fmt.Printf("      %s", localURL(p.port))
		if p.percent > 0 {
			storage := "no disk"
			if p.disk > 0 {
				storage = fmt.Sprintf("%d GiB disk", p.disk)
			}
			fmt.Printf("  |  %d%%  %.2f CPU  %d MiB RAM  %s", p.percent, p.cpu, p.memory, storage)
		}
		fmt.Println()
	}
}

func sortNewestFirst(ps []project) {
	sort.Slice(ps, func(i, j int) bool {
		if ps[i].added.Equal(ps[j].added) {
			return ps[i].name < ps[j].name
		}
		return ps[i].added.After(ps[j].added)
	})
}

func usage() {
	fmt.Println("Hornhoof commands: list | create NAME [50|75|100] [DISK_GiB] | open NAME | start NAME | stop NAME | restart NAME | resources NAME [50|75|100] | update NAME [DISK_GiB] | delete NAME")
}

func run(args []string) error {
	if len(args) == 1 && (args[0] == "--help" || args[0] == "help") {
		usage()
		return nil
	}
	interactive := len(args) == 0
	for {
		ps, err := projects()
		if err != nil {
			return err
		}
		if !interactive && args[0] == "connect" {
			return connectPlan(ps, args[1:])
		}
		old, err := legacyProjects()
		if err != nil {
			return err
		}
		ps = append(ps, old...)
		if !interactive && (len(args) != 1 || args[0] != "list") {
			return dispatch(args, false, ps)
		}
		readDiskDates(ps)
		sortNewestFirst(ps)
		if !interactive {
			showProjects(ps)
			return nil
		}
		cmd, err := menuCommand(ps)
		if err == nil {
			if cmd == nil {
				return nil
			}
			err = dispatch(cmd, true, ps)
		}
		if err == errNoInput {
			return nil
		}
		if err != nil {
			fmt.Fprintln(os.Stderr, "Hornhoof:", err)
		}
	}
}

func dispatch(args []string, interactive bool, ps []project) error {
	options, err := parseCommand(args)
	if err != nil {
		return err
	}
	if interactive && options.action == "create" {
		if !companyname.Valid(options.name) {
			return fmt.Errorf("enter a company name of 1 to 80 characters")
		}
		options.display = options.name
		options.name = localProjectKey(options.display)
	}
	return manageProject(options, interactive, ps)
}

func manageProject(options commandOptions, interactive bool, ps []project) error {
	var err error
	action, name := options.action, options.name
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
		return configure(options, interactive, nil, ps)
	}
	if p == nil && action == "delete" {
		p, err = pendingDeletion(name)
		if err != nil {
			return err
		}
	}
	if p == nil {
		return fmt.Errorf("unknown project %q", name)
	}
	if action == "delete" {
		return deleteProject(*p)
	}
	if p.legacy != nil {
		return legacyAction(*p, action)
	}
	switch action {
	case "resources", "update":
		if err := configure(options, interactive, p, ps); err != nil {
			return err
		}
		if p.state == "running" {
			latest, err := projects()
			if err != nil {
				return err
			}
			for _, current := range latest {
				if current.name == name {
					return restoreAgentModels(current)
				}
			}
		}
		return nil
	case "open":
		if p.state != "running" {
			return fmt.Errorf("project %s is %s; start it first", name, p.state)
		}
		if err := readyProject(*p); err != nil {
			return err
		}
		openProject(p.port)
	case "start", "stop", "restart":
		if _, e := docker(action, p.id); e != nil {
			return e
		}
		if action != "stop" {
			if err := readyProject(*p); err != nil {
				return err
			}
		}
		fmt.Printf("%s: %s completed.\n", p.name, action)
	default:
		usage()
		return fmt.Errorf("unknown action %q", action)
	}
	return nil
}
func readyProject(p project) error {
	if err := waitReady(p.port); err != nil {
		return err
	}
	return restoreAgentModels(p)
}

func menuCommand(ps []project) ([]string, error) {
	showProjects(ps)
	fmt.Println("\nQ closes the menu and leaves projects running.")
	prompt := "New company name [home]: "
	if len(ps) > 0 {
		prompt = "Enter a project number or a new company name: "
	}
	v, err := ask(prompt)
	if err != nil {
		return nil, err
	}
	if strings.EqualFold(v, "q") {
		return nil, nil
	}
	if len(ps) == 0 {
		if v == "" {
			v = "home"
		}
		return []string{"create", v}, nil
	}
	if v == "" {
		return nil, fmt.Errorf("enter a project number or new project name")
	}
	digits := strings.TrimPrefix(strings.TrimPrefix(v, "+"), "-")
	if digits == "" || strings.Trim(digits, "0123456789") != "" {
		return []string{"create", v}, nil
	}
	i, err := strconv.Atoi(v)
	if err != nil || i < 1 || i > len(ps) {
		return nil, fmt.Errorf("choose a number between 1 and %d", len(ps))
	}
	p := ps[i-1]
	actions := []string{"open", "start", "stop", "restart"}
	if p.percent > 0 {
		actions = append(actions, "resources", "update")
	}
	actions = append(actions, "delete")
	for n, a := range actions {
		fmt.Printf("  %d. %s\n", n+1, a)
	}
	v, err = ask("Action (Q to exit): ")
	if err != nil {
		return nil, err
	}
	if strings.EqualFold(v, "q") {
		return nil, nil
	}
	i, err = strconv.Atoi(v)
	if err != nil || i < 1 || i > len(actions) {
		return nil, fmt.Errorf("invalid action")
	}
	return []string{actions[i-1], p.name}, nil
}

func localProjectKey(display string) string {
	key := strings.Join(strings.Fields(strings.ToLower(display)), "-")
	if validName(key) {
		return key
	}
	sum := sha256.Sum256([]byte(display))
	return fmt.Sprintf("company-%x", sum[:8])
}

type commandOptions struct{ action, name, profile, disk, display string }

func parseCommand(args []string) (o commandOptions, err error) {
	if len(args) < 2 || len(args) > 4 {
		usage()
		return o, fmt.Errorf("expected an action and project name")
	}
	o.action, o.name = args[0], args[1]
	if len(args) >= 3 {
		switch o.action {
		case "create", "resources":
			o.profile = args[2]
		case "update":
			o.disk = args[2]
		default:
			return o, fmt.Errorf("unexpected argument for %s", o.action)
		}
	}
	if len(args) == 4 {
		if o.action != "create" {
			return o, fmt.Errorf("unexpected argument for %s", o.action)
		}
		o.disk = args[3]
	}
	return o, nil
}
func configure(o commandOptions, interactive bool, p *project, ps []project) error {
	c, e := dockerCapacity()
	if e != nil {
		return e
	}
	var percent, size int
	if p != nil {
		o.display = p.display
		percent, size = p.percent, p.disk
	}
	if o.action != "update" {
		percent, e = chooseProfile(c, o.profile)
		if e != nil {
			return e
		}
	}
	if size == 0 && o.action != "resources" {
		if o.disk == "" && (interactive || o.action == "create" && o.profile == "") {
			o.disk, e = ask("Project disk capacity in GiB [20]: ")
			if e != nil {
				return e
			}
		}
		size, e = diskSize(o.disk)
		if e != nil {
			return e
		}
	} else if o.disk != "" {
		return fmt.Errorf("project disk already exists at %d GiB", size)
	}
	return setProject(o.name, o.display, p, ps, percent, size, c, o.action == "update")
}
func main() {
	err := cacheRelease()
	if err == nil {
		err = run(os.Args[1:])
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "Hornhoof:", err)
		os.Exit(1)
	}
}
