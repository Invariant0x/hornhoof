// Package tracker owns the company goal and the independently verifiable outcomes below it.
package tracker

import (
	"crypto/rand"
	"encoding/json"
	"errors"
	"io/fs"
	"slices"
	"strconv"
	"strings"
	"sync"
	"unicode/utf8"
)

type Disk interface {
	ReadFile(string) ([]byte, error)
	WriteFile(string, []byte) error
}
type Step struct {
	Title     string `json:"title"`
	Criterion string `json:"criterion"`
}
type Review struct {
	Result   string `json:"result"`
	Feedback string `json:"feedback"`
}
type Goal struct {
	Reviews []Review `json:"reviews,omitempty"`
	Step
	ID       string `json:"id"`
	Parent   string `json:"parent,omitempty"`
	Assignee string `json:"assignee,omitempty"`
	Result   string `json:"result,omitempty"`
	Accepted bool   `json:"accepted,omitempty"`
	Pending  bool   `json:"pending,omitempty"`
}
type Board struct {
	Version int    `json:"version"`
	Goals   []Goal `json:"goals"`
}

func (g Goal) Round() string { return strconv.Itoa(len(g.Reviews) + 1) }

type Change struct {
	Feedback string `json:"feedback"`
	Round    string `json:"round"`
	Step
	Version  *int   `json:"version"`
	Action   string `json:"action"`
	Goal     string `json:"goal"`
	Steps    []Step `json:"steps"`
	Result   string `json:"result"`
	Assignee string `json:"assignee"`
}

var (
	Invalid  = errors.New("invalid goal data")
	Conflict = errors.New("goal changed")
	Missing  = errors.New("unknown goal")
	Denied   = errors.New("outside assignment")
)

type Store struct {
	cached *Board
	Disk   Disk
	mu     sync.Mutex
}

const file = "tracker.json"

func (s *Store) save(b Board) error {
	data, e := json.Marshal(b)
	if e != nil {
		return e
	}
	if err := s.Disk.WriteFile(file, data); err != nil {
		return err
	}
	s.cached = &b
	return nil
}
func (s *Store) load() (Board, error) {
	if s.cached != nil {
		return *s.cached, nil
	}
	b, e := s.readDisk()
	if e == nil {
		s.cached = &b
	}
	return b, e
}
func (s *Store) readDisk() (Board, error) {
	b := Board{Goals: []Goal{}}
	data, e := s.Disk.ReadFile(file)
	if e == nil {
		if err := json.Unmarshal(data, &b); err != nil {
			return Board{}, err
		}
		// A report retires any older, undelivered assignment notice from that round.
		for i, g := range b.Goals {
			if g.Result != "" || g.Accepted {
				b.Goals[i].Pending = false
			}
		}
		if err := b.validateTree(); err != nil {
			return Board{}, err
		}
		return b, nil
	}
	if !errors.Is(e, fs.ErrNotExist) {
		return b, e
	}
	// Only the initial read consults the retired format. Keep even a long original goal intact.
	raw, e := s.Disk.ReadFile("goal.json")
	if errors.Is(e, fs.ErrNotExist) {
		return b, nil
	}
	if e != nil {
		return b, e
	}
	var old struct{ Goal string }
	if e = json.Unmarshal(raw, &old); e != nil {
		return b, e
	}
	if strings.TrimSpace(old.Goal) == "" {
		return b, nil
	}
	b.Goals = append(b.Goals, Goal{ID: rand.Text(), Step: Step{Title: old.Goal}})
	b.Version = 1
	return b, s.save(b)
}
func (s *Store) Read() (Board, error) { s.mu.Lock(); defer s.mu.Unlock(); return s.load() }

// Parent-first order makes progress aggregation linear and rules out cycles on restore.
func (b Board) validateTree() error {
	seen := make(map[string]bool, len(b.Goals))
	if b.Version < 1 || len(b.Goals) == 0 {
		return errors.New("invalid saved tracker")
	}
	for i, g := range b.Goals {
		if g.ID == "" || seen[g.ID] || !validText(g.Title, 4000) || (i == 0 && g.Parent != "") || (i > 0 && !seen[g.Parent]) {
			return errors.New("invalid saved goal tree")
		}
		seen[g.ID] = true
	}
	return nil
}
func (b Board) Find(id string) *Goal {
	for i := range b.Goals {
		if b.Goals[i].ID == id {
			return &b.Goals[i]
		}
	}
	return nil
}
func (b Board) hasChildren(id string) bool {
	for _, g := range b.Goals {
		if g.Parent == id {
			return true
		}
	}
	return false
}
func validText(v string, limit int) bool {
	return strings.TrimSpace(v) != "" && utf8.RuneCountInString(v) <= limit
}
func (step Step) clean() (Step, bool) {
	step.Title = strings.TrimSpace(step.Title)
	step.Criterion = strings.TrimSpace(step.Criterion)
	return step, validText(step.Title, 4000) && validText(step.Criterion, 600)
}
func (b *Board) add(parent string, steps []Step) error {
	if len(steps) == 0 || len(steps) > 8 {
		return Invalid
	}
	names := map[string]bool{}
	for _, g := range b.Goals {
		if g.Parent == parent {
			names[strings.ToLower(g.Title)] = true
		}
	}
	for _, step := range steps {
		next, ok := step.clean()
		name := strings.ToLower(next.Title)
		if (!ok && !(parent == "" && validText(next.Title, 4000) && next.Criterion == "")) || names[name] {
			return Invalid
		}
		names[name] = true
		b.Goals = append(b.Goals, Goal{ID: rand.Text(), Parent: parent, Step: next})
	}
	return nil
}
func (b *Board) change(c Change) error {
	if c.Action == "create" {
		if len(b.Goals) > 0 {
			return Conflict
		}
		return b.add("", []Step{c.Step})
	}
	g := b.Find(c.Goal)
	if g == nil {
		return Missing
	}
	if b.Progress()[g.ID].State == "done" {
		return Conflict
	}
	switch c.Action {
	case "edit":
		if g.Assignee != "" || g.Result != "" {
			return Conflict
		}
		next, ok := c.Step.clean()
		if !ok {
			return Invalid
		}
		g.Step = next
	case "expand":
		if g.Result != "" || g.Assignee != "" {
			return Conflict
		}
		return b.add(g.ID, c.Steps)
	case "assign":
		if b.hasChildren(g.ID) || g.Result != "" || g.Assignee != "" {
			return Conflict
		}
		if c.Assignee == "" || g.Criterion == "" {
			return Invalid
		}
		g.Assignee = c.Assignee
		g.Pending = true
	case "report":
		if b.hasChildren(g.ID) || g.Result != "" {
			return Conflict
		}
		if !validText(c.Result, 4000) || g.Criterion == "" {
			return Invalid
		}
		g.Pending = false
		g.Result = strings.TrimSpace(c.Result)
	case "accept", "reopen":
		if g.Result == "" {
			return Conflict
		}
		if c.Action == "accept" {
			g.Accepted = true
		} else {
			if !validText(c.Feedback, 1200) {
				return Invalid
			}
			g.Reviews = append(slices.Clone(g.Reviews), Review{Result: g.Result, Feedback: strings.TrimSpace(c.Feedback)})
			g.Result = ""
			g.Pending = g.Assignee != ""
		}
	default:
		return Invalid
	}
	return nil
}

// A room can report only on its assigned goal. The version check protects browser edits across tabs.
func (s *Store) Apply(c Change, agent string) (Board, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	b, e := s.load()
	if e != nil {
		return Board{}, e
	}
	if agent != "" {
		g := b.Find(c.Goal)
		if c.Action != "report" || g == nil || g.Assignee != agent {
			return Board{}, Denied
		}
		if c.Round != g.Round() {
			return Board{}, Conflict
		}
		if g.Result != "" && g.Result == strings.TrimSpace(c.Result) {
			return b, nil
		}
	} else if c.Version == nil || *c.Version != b.Version {
		return Board{}, Conflict
	}
	b.Goals = slices.Clone(b.Goals)
	if e = b.change(c); e != nil {
		return Board{}, e
	}
	b.Version++
	return b, s.save(b)
}

// Mail writes run outside the tracker lock. Duplicate attempts use the same delivery ID.
func (s *Store) Deliver(to string, send func(Goal) bool) error {
	b, e := s.Read()
	if e != nil {
		return e
	}
	sent := map[string]string{}
	for _, g := range b.Goals {
		if g.Pending && g.Assignee == to && send(g) {
			sent[g.ID] = g.Round()
		}
	}
	if len(sent) == 0 {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	b, e = s.load()
	if e != nil {
		return e
	}
	changed := false
	for i, g := range b.Goals {
		if g.Pending && g.Assignee == to && sent[g.ID] == g.Round() {
			if !changed {
				b.Goals = slices.Clone(b.Goals)
				changed = true
			}
			b.Goals[i].Pending = false
		}
	}
	if changed {
		return s.save(b)
	}
	return nil
}

type Status struct {
	State string `json:"state"`
	Done  int    `json:"done"`
	Total int    `json:"total"`
}

// Children are appended after their parent. Count accepted leaves once, irrespective of depth.
func (b Board) Progress() map[string]Status {
	byID := make(map[string]Status, len(b.Goals))
	for i := len(b.Goals) - 1; i >= 0; i-- {
		g := b.Goals[i]
		s := byID[g.ID]
		if s.Total == 0 {
			s.Total = 1
			s.State = "ready"
			switch {
			case g.Accepted:
				s.Done = 1
			case g.Result != "":
				s.State = "review"
			case len(g.Reviews) > 0:
				s.State = "revision"
			case g.Assignee != "":
				s.State = "assigned"
			}
		} else {
			s.State = "plan"
		}
		if s.Done == s.Total {
			s.State = "done"
		}
		byID[g.ID] = s
		if g.Parent != "" {
			p := byID[g.Parent]
			p.Total += s.Total
			p.Done += s.Done
			byID[g.Parent] = p
		}
	}
	return byID
}
