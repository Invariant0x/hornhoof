package main

import (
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

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type agentInput struct {
	ID       string `json:"id"`
	Provider string `json:"provider"`
	Text     string `json:"text"`
}
type agentTurn struct {
	agentInput
	State string `json:"state"`
	Reply string `json:"reply,omitempty"`
	At    int64  `json:"at,omitempty"`
}
type agentRoom struct {
	store        projectStore
	models       *agentModels
	sessions     *agentSessions
	mu           sync.Mutex
	pending      []agentTurn
	loaded, busy bool
}
type opening struct {
	ID     string `json:"id"`
	Author string `json:"author"`
}
type roomView struct {
	Welcome opening         `json:"welcome"`
	Turns   []agentTurn     `json:"turns"`
	Models  []plan.Provider `json:"models"`
}

const transcript = "orchestrator-inbox.json"

var messageID = regexp.MustCompile(`^msg_[a-zA-Z0-9]{1,56}$`)

func (room *agentRoom) save(q []agentTurn) error {
	data, err := json.Marshal(q)
	if err == nil {
		err = room.store.WriteFile(transcript, data)
	}
	if err == nil {
		room.pending = q
	}
	return err
}
func (room *agentRoom) load() error {
	if room.loaded {
		return nil
	}
	b, err := room.store.ReadFile(transcript)
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	var q []agentTurn
	if err == nil {
		if err = json.Unmarshal(b, &q); err != nil {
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
	room.loaded = true
	return nil
}

// OpenCode's own session is the durable conversation. The inbox holds only outstanding deliveries.
func history(store projectStore, id string) ([]agentTurn, error) {
	b, err := store.ReadFile(opencode.Filename(id))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	var archive struct{ Messages []opencode.Message }
	if err = json.Unmarshal(b, &archive); err != nil {
		return nil, err
	}
	turns := []agentTurn{}
	index := map[string]int{}
	for _, msg := range archive.Messages {
		var parts []string
		for _, p := range msg.Parts {
			if p.Type == "text" && !p.Synthetic && !p.Ignored && p.Text != "" {
				parts = append(parts, p.Text)
			}
		}
		text := strings.Join(parts, "\n")
		if msg.Info.Role == "user" {
			if text == "" {
				continue
			}
			index[msg.Info.ID] = len(turns)
			turns = append(turns, agentTurn{agentInput: agentInput{msg.Info.ID, id, text}, State: "running", At: msg.Info.Time.Created})
			continue
		}
		i, ok := index[msg.Info.ParentID]
		if !ok {
			continue
		}
		if len(msg.Info.Error) > 0 && string(msg.Info.Error) != "null" {
			turns[i].State = "failed"
		}
		if text != "" {
			turns[i].Reply += text
			if msg.Info.Time.Completed > 0 {
				turns[i].State = "done"
			}
		}
	}
	return turns, nil
}
func (room *agentRoom) view(companyID string, input *agentInput) (roomView, int) {
	room.mu.Lock()
	defer room.mu.Unlock()
	if err := room.load(); err != nil {
		return roomView{}, 500
	}
	all := []agentTurn{}
	positions := map[string]int{}
	for _, p := range plan.Providers {
		turns, err := history(room.store, p.ID)
		if err != nil {
			return roomView{}, 500
		}
		for _, t := range turns {
			positions[t.ID] = len(all)
			all = append(all, t)
		}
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
	if input != nil {
		input.Text = strings.TrimSpace(input.Text)
		if !messageID.MatchString(input.ID) || input.Text == "" || len(input.Text) > 16384 || !plan.Valid(input.Provider) {
			return roomView{}, 400
		}
		if i, ok := positions[input.ID]; ok {
			if all[i].agentInput != *input {
				return roomView{}, 409
			}
		} else {
			if !room.models.available(input.Provider) {
				return roomView{}, 409
			}
			t := agentTurn{agentInput: *input, At: time.Now().UnixMilli(), State: "queued"}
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
	slices.SortStableFunc(all, func(a, b agentTurn) int {
		if a.At < b.At {
			return -1
		}
		if a.At > b.At {
			return 1
		}
		return 0
	})
	return roomView{opening{companyID + "/welcome", "orchestrator"}, all, room.models.providers()}, 200
}
func (room *agentRoom) next() int {
	return slices.IndexFunc(room.pending, func(t agentTurn) bool { return t.State == "queued" && room.models.available(t.Provider) })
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
		q[i].State = "running"
		t := q[i]
		if room.save(q) != nil {
			return
		}
		room.mu.Unlock()
		ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
		s, err := room.sessions.open(ctx, t.Provider)
		if err == nil {
			err = s.Prompt(ctx, t.ID, t.Text)
		}
		cancel()
		room.mu.Lock()
		q = slices.Clone(room.pending)
		if err == nil {
			q = slices.Delete(q, i, i+1)
		} else {
			q[i].State = "failed"
		}
		if room.save(q) != nil {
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
	var input *agentInput
	switch r.Method {
	case "GET":
	case "POST":
		if r.Header.Get("Origin") != "http://"+r.Host {
			http.Error(w, "Forbidden", 403)
			return
		}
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
	view, status := room.view(c.ID, input)
	if status != 200 {
		http.Error(w, http.StatusText(status), status)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(view)
}
