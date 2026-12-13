package main

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"
)

type agentInput struct {
	ID       string `json:"id"`
	Provider string `json:"provider"`
	Text     string `json:"text"`
}
type agentTurn struct {
	ReplyAt int64    `json:"replyAt,omitempty"`
	Steps   []string `json:"steps,omitempty"`
	agentInput
	State       string `json:"state"`
	Reply       string `json:"reply,omitempty"`
	At          int64  `json:"at,omitempty"`
	RequestedBy string `json:"requestedBy,omitempty"`
	binding     *connectionChoice
}
type agentRoom struct {
	goals              *tracker.Store
	mail               *mailbox
	agent              string
	store              projectStore
	models             *agentModels
	sessions           *agentSessions
	access             *teamAccess
	mu                 sync.Mutex
	pending            []agentTurn
	loaded, busy       bool
	retryFinal         bool
	selectedProvider   string
	connectionWatchers map[chan struct{}]string
}
type opening struct {
	ID     string `json:"id"`
	Author string `json:"author"`
}
type goalReference struct {
	ID    string `json:"id"`
	Title string `json:"title"`
}
type roomView struct {
	CompanyGoal      *goalReference            `json:"companyGoal,omitempty"`
	Inbox            *mailCounts               `json:"inbox,omitempty"`
	Welcome          opening                   `json:"welcome"`
	Turns            []agentTurn               `json:"turns"`
	Models           []plan.Provider           `json:"models"`
	SelectedProvider string                    `json:"selectedProvider,omitempty"`
	EndpointChoices  map[string]endpointChoice `json:"endpointChoices,omitempty"`
}

const transcript = "orchestrator-inbox.json"

var messageID = regexp.MustCompile(`^msg_[a-zA-Z0-9]{1,56}$`)

func (room *agentRoom) queueFile() string {
	if room.agent == "" || room.agent == "orchestrator" {
		return transcript
	}
	return "agent-" + room.agent + "-queue.json"
}
func (room *agentRoom) save(q []agentTurn) error {
	data, err := encodeQueuedTurns(q)
	if err == nil {
		err = room.store.WriteFile(room.queueFile(), data)
	}
	if err == nil {
		room.pending = q
	}
	return err
}
func (room *agentRoom) load() error {
	if room.retryFinal {
		if err := room.save(room.pending); err != nil {
			return err
		}
		room.retryFinal = false
	}

	if room.loaded {
		return nil
	}
	b, err := room.store.ReadFile(room.queueFile())
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	var q []agentTurn
	if err == nil {
		if q, err = decodeQueuedTurns(b); err != nil {
			return err
		}
	}
	dirty := false
	for i := range q {
		if q[i].State == "running" {
			q[i].State = "interrupted"
			dirty = true
		}
	}
	if dirty {
		if err := room.save(q); err != nil {
			return err
		}
	}
	room.pending = q
	if err := room.loadConnection(); err != nil {
		return err
	}
	room.loaded = true
	return nil
}

func (room *agentRoom) turns() ([]agentTurn, error) {
	all := []agentTurn{}
	for _, p := range room.models.allProviders() {
		turns, err := room.sessions.archives.history(p.ID)
		if err != nil {
			return nil, err
		}
		all = append(all, turns...)
	}
	if len(room.pending) == 0 {
		return all, nil
	}
	positions := make(map[string]int, len(all))
	for i, t := range all {
		positions[t.ID] = i
	}
	for _, t := range room.pending {
		if i, ok := positions[t.ID]; ok {
			if all[i].State != "done" {
				all[i].State = t.State
			}
		} else {
			positions[t.ID] = len(all)
			all = append(all, t)
		}
	}
	return all, nil
}

func (room *agentRoom) view(companyID string, input *agentInput, actor string) (roomView, int) {
	room.mu.Lock()
	defer room.mu.Unlock()
	if err := room.load(); err != nil {
		return roomView{}, 500
	}
	all, err := room.turns()
	if err != nil {
		return roomView{}, 500
	}
	allowed := room.access.authorizer(actor, room.sessions.agent)
	if input != nil {
		input.Text = strings.TrimSpace(input.Text)
		if !messageID.MatchString(input.ID) || input.Text == "" || len(input.Text) > 16384 || !plan.Valid(input.Provider) {
			return roomView{}, 400
		}
		if i := slices.IndexFunc(all, func(t agentTurn) bool { return t.ID == input.ID }); i >= 0 {
			if all[i].agentInput != *input {
				return roomView{}, 409
			}
		} else {
			if !allowed(input.Provider) {
				return roomView{}, 403
			}
			m, active := room.models.get(input.Provider)
			if (room.selectedProvider != "" && room.selectedProvider != input.Provider) || !active {
				return roomView{}, 409
			}
			t := agentTurn{agentInput: *input, At: time.Now().UnixMilli(), State: "queued", RequestedBy: actor}
			if m.revision != "" {
				t.binding = &connectionChoice{Provider: input.Provider, Revision: m.revision}
			}
			if err := room.save(append(slices.Clone(room.pending), t)); err != nil {
				return roomView{}, 507
			}
			all = append(all, t)
		}
	}
	if !room.busy && room.next() >= 0 {
		room.busy = true
		go room.deliver()
	}
	slices.SortStableFunc(all, func(a, b agentTurn) int { return cmp.Compare(a.At, b.At) })
	for i := range all {
		all[i].RequestedBy = ""
	}
	models := []plan.Provider{}
	for _, p := range room.models.providers() {
		if allowed(p.ID) {
			models = append(models, p)
		}
	}
	selected := room.selectedProvider
	if selected != "" && !allowed(selected) {
		selected = ""
		models = []plan.Provider{}
	}
	view := roomView{Welcome: opening{companyID + "/welcome", room.agent}, Turns: all, Models: models, SelectedProvider: selected}
	if counts, err := room.mail.summary(); err == nil {
		view.Inbox = &counts
	}
	return view, 200
}
func (room *agentRoom) next() int {
	return slices.IndexFunc(room.pending, func(t agentTurn) bool { return t.State == "queued" && room.models.available(t.Provider) })
}
func (room *agentRoom) canDeliver(t agentTurn) bool {
	if t.RequestedBy == "" || !room.access.authorizer(t.RequestedBy, room.sessions.agent)(t.Provider) {
		return false
	}
	m, active := room.models.get(t.Provider)
	if !active {
		return false
	}
	if t.binding != nil {
		return validateBinding(t) == nil && t.binding.Revision == m.revision
	}
	return m.revision == ""
}
func (room *agentRoom) deliver() {
	room.mu.Lock()
	defer func() { room.busy = false; room.mu.Unlock() }()
	for {
		i := room.next()
		if i < 0 {
			return
		}
		q := slices.Clone(room.pending)
		t := q[i]
		if !room.canDeliver(t) {
			q[i].State = "interrupted"
			if room.save(q) != nil {
				room.pending = q
				room.retryFinal = true
				return
			}
			continue
		}
		q[i].State = "running"
		if room.save(q) != nil {
			return
		}
		room.mu.Unlock()
		ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
		revision := ""
		if t.binding != nil {
			revision = t.binding.Revision
		}
		s, err := room.sessions.openBound(ctx, t.Provider, revision)
		allowed := room.canDeliver(t)
		if allowed && err == nil {
			err = s.Prompt(ctx, t.ID, t.Text)
		}
		cancel()
		room.mu.Lock()
		q = slices.Clone(room.pending)
		if !allowed {
			q[i].State = "interrupted"
		} else if err == nil {
			q = slices.Delete(q, i, i+1)
		} else {
			q[i].State = "failed"
		}
		if room.save(q) != nil {
			// Retain the known outcome. Retry only its journal commit when the project can write again.
			room.pending = q
			room.retryFinal = true
			return
		}
	}
}

func (room *agentRoom) company(w http.ResponseWriter, r *http.Request) *company {
	w.Header().Set("Cache-Control", "no-store")
	if !localRequest(r) {
		http.Error(w, "Forbidden", 403)
		return nil
	}
	state, err := readState(room.store)
	if err != nil {
		http.Error(w, "Could not open company", 500)
		return nil
	}
	if state.Company == nil {
		http.Error(w, "Create your company first", 409)
		return nil
	}
	return state.Company
}
func (room *agentRoom) serve(w http.ResponseWriter, r *http.Request) {
	c := room.company(w, r)
	if c == nil {
		return
	}
	if r.Method == "POST" && r.Header.Get("Origin") != "http://"+r.Host {
		http.Error(w, "Forbidden", 403)
		return
	}
	room.conversation(w, r, c, "owner", true)
}
func (room *agentRoom) conversation(w http.ResponseWriter, r *http.Request, c *company, actor string, localOwner bool) {
	var input *agentInput
	switch r.Method {
	case "GET":
	case "POST":
		input = new(agentInput)
		if r.Header.Get("Content-Type") != "application/json" || json.NewDecoder(http.MaxBytesReader(w, r.Body, 24576)).Decode(input) != nil {
			http.Error(w, "Invalid message", 400)
			return
		}
	default:
		w.Header().Set("Allow", "GET, POST")
		w.WriteHeader(405)
		return
	}
	view, status := room.view(c.ID, input, actor)
	if status != 200 {
		http.Error(w, http.StatusText(status), status)
		return
	}
	if room.goals != nil {
		if b, err := room.goals.Read(); err == nil && len(b.Goals) > 0 {
			root := b.Goals[0]
			view.CompanyGoal = &goalReference{ID: root.ID, Title: root.Title}
		}
	}
	if localOwner && actor == "owner" {
		view.EndpointChoices = room.models.endpointChoices()
	}
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(view)
}
