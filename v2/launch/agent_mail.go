package main

import (
	"crypto/rand"
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"slices"
	"strings"
	"sync"
	"time"
)

type mailParty struct {
	Kind       string  `json:"kind"`
	ID         string  `json:"id"`
	Name       string  `json:"name"`
	Role       *string `json:"role"`
	Department any     `json:"department"`
}
type letter struct {
	ID         string    `json:"id"`
	Sender     mailParty `json:"sender"`
	Kind       string    `json:"kind"`
	Source     *string   `json:"source"`
	Task       any       `json:"task"`
	ReceivedAt time.Time `json:"receivedAt"`
	Text       string    `json:"text"`
	Unread     bool      `json:"unread"`
}
type delivery struct {
	State   string `json:"state,omitempty"`
	Request string
	Letter  letter
}
type mailPage struct {
	Letters     []letter `json:"letters"`
	Total       int      `json:"total"`
	UnreadCount int      `json:"unreadCount"`
	More        bool     `json:"more"`
	Mode        *string  `json:"mode"`
	Inherited   string   `json:"inheritedMode"`
	Effective   string   `json:"effectiveMode"`
	Change      bool     `json:"canChangeMode"`
	Mark        bool     `json:"canMarkRead"`
}
type mailbox struct {
	agent  string
	counts mailCounts
	disk   projectStore
	mu     sync.Mutex
	rows   []delivery
	loaded bool
}

func (m *mailbox) load() error {
	if m.loaded {
		return nil
	}
	b, e := m.disk.ReadFile("letters-" + m.agent + ".json")
	if e != nil && !errors.Is(e, fs.ErrNotExist) {
		return e
	}
	if e == nil {
		if e = json.Unmarshal(b, &m.rows); e != nil {
			return e
		}
	}
	// Older releases used the visible unread bit as the processing receipt.
	for i := range m.rows {
		if m.rows[i].State == "" && m.rows[i].Letter.Unread {
			m.rows[i].State = "pending"
		}
	}
	m.index(m.rows)
	m.loaded = true
	return nil
}
func (m *mailbox) save(rows []delivery) bool {
	b, e := json.Marshal(rows)
	if e != nil || (len(rows) > len(m.rows) && len(b) > 16<<20) || m.disk.WriteFile("letters-"+m.agent+".json", b) != nil {
		return false
	}
	m.rows = rows
	m.index(rows)
	return true
}
func (m *mailbox) send(req, text string, from mailParty) (letter, int) {
	text = strings.TrimSpace(text)
	if text == "" || len(text) > 16384 || len(req) < 1 || len(req) > 80 {
		return letter{}, 400
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.load() != nil {
		return letter{}, 500
	}
	for _, x := range m.rows {
		if x.Letter.Sender.Kind == from.Kind && x.Letter.Sender.ID == from.ID && x.Request == req {
			if x.Letter.Text != text {
				return letter{}, 409
			}
			return x.Letter, 200
		}
	}
	l := letter{ID: rand.Text(), Kind: "message", Text: text, Sender: from, ReceivedAt: time.Now().UTC(), Unread: true}
	if !m.save(append(slices.Clone(m.rows), delivery{Request: req, Letter: l, State: "pending"})) {
		return letter{}, 507
	}
	return l, 201
}
func (m *mailbox) page(before string, limit int) (mailPage, int) {
	p := mailPage{Letters: []letter{}, Inherited: "inbox", Effective: "inbox", Mark: true}
	if limit < 1 || limit > 200 {
		return p, 400
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.load() != nil {
		return p, 500
	}
	p.Total = m.counts.Total
	p.UnreadCount = m.counts.Unread
	found := before == ""
	for i := len(m.rows) - 1; i >= 0; i-- {
		x := m.rows[i]
		if !found {
			found = before == x.Letter.ID
			continue
		}
		if len(p.Letters) < limit {
			p.Letters = append(p.Letters, x.Letter)
		} else {
			p.More = true
			break
		}
	}
	if !found {
		return p, 400
	}
	return p, 200
}

// Agents process the oldest outstanding letters first. Only acknowledgement consumes them.
func (m *mailbox) pull() ([]letter, int) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.load() != nil {
		return nil, 500
	}
	batch := []letter{}
	for _, row := range m.rows {
		if row.State == "pending" {
			batch = append(batch, row.Letter)
			if len(batch) == 16 {
				break
			}
		}
	}
	return batch, 200
}

type mailCounts struct {
	Total  int `json:"total"`
	Unread int `json:"unread"`
}

func (m *mailbox) index(rows []delivery) {
	m.counts = mailCounts{Total: len(rows)}
	for _, r := range rows {
		if r.Letter.Unread {
			m.counts.Unread++
		}
	}
}
func (m *mailbox) summary() (mailCounts, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	err := m.load()
	return m.counts, err
}
func (m *mailbox) mark(all bool, ids []string, agentReceipt bool) (int, int) {
	if all == (len(ids) > 0) || len(ids) > 200 {
		return 0, 400
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.load() != nil {
		return 0, 500
	}
	wanted := map[string]bool{}
	for _, id := range ids {
		wanted[id] = true
	}
	rows := slices.Clone(m.rows)
	unread, changed := 0, false
	for i := range rows {
		x := &rows[i]
		if all || wanted[x.Letter.ID] {
			changed = changed || x.Letter.Unread
			x.Letter.Unread = false
			if agentReceipt && x.State == "pending" {
				x.State = "done"
				changed = true
			}
			delete(wanted, x.Letter.ID)
		}
		if x.Letter.Unread {
			unread++
		}
	}
	if len(wanted) > 0 {
		return 0, 404
	}
	if changed && !m.save(rows) {
		return 0, 507
	}
	return unread, 200
}
func result(w http.ResponseWriter, status int, value any) {
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	if status >= 400 {
		value = map[string]string{"error": http.StatusText(status)}
	}
	if status != 204 {
		json.NewEncoder(w).Encode(value)
	}
}
