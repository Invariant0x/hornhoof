package main

import (
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"slices"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type connectionChoice struct {
	Provider string `json:"provider"`
	Revision string `json:"revision,omitempty"`
}

type connectionUpdate struct {
	Provider         string  `json:"provider"`
	ExpectedProvider *string `json:"expectedProvider"`
	TargetVersion    *string `json:"targetVersion"`
}

func connectionFile(agent string) string {
	return "agent-" + agent + "-connection.json"
}

func readConnection(store projectStore, agent string) (string, error) {
	b, err := store.ReadFile(connectionFile(agent))
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return "", nil
		}
		return "", err
	}
	var c connectionChoice
	if json.Unmarshal(b, &c) != nil || !plan.Valid(c.Provider) {
		return "", errors.New("invalid connection file")
	}
	return c.Provider, nil
}

func (room *agentRoom) loadConnection() error {
	provider, err := readConnection(room.store, room.agent)
	if err != nil {
		return err
	}
	room.selectedProvider = provider
	return nil
}

func (t *companyService) connectionRequest(w http.ResponseWriter, r *http.Request, a teamAgent, who person, local bool) {
	if !local || !who.Owner {
		result(w, 403, nil)
		return
	}
	if r.Method != "PUT" {
		result(w, 405, nil)
		return
	}
	var in connectionUpdate
	if !decode(w, r, &in) {
		return
	}
	room := t.room(a)
	result(w, room.chooseConnection(in.Provider, in.ExpectedProvider, in.TargetVersion), nil)
}

func (room *agentRoom) connectionAllowed(id string) bool {
	chosen, err := readConnection(room.store, room.agent)
	return err == nil && (chosen == "" || chosen == id)
}

func (room *agentRoom) watchConnection(id string) (<-chan struct{}, func(), bool) {
	room.mu.Lock()
	defer room.mu.Unlock()
	if !room.connectionAllowed(id) {
		return nil, nil, false
	}
	if room.connectionWatchers == nil {
		room.connectionWatchers = make(map[chan struct{}]string)
	}
	ch := make(chan struct{})
	room.connectionWatchers[ch] = id
	return ch, func() {
		room.mu.Lock()
		delete(room.connectionWatchers, ch)
		room.mu.Unlock()
	}, true
}

func (t *companyService) planningProviders() []plan.Provider {
	if t.models.catalog == nil {
		return nil
	}
	chosen, err := readConnection(t.disk, "orchestrator")
	if err != nil {
		return nil
	}
	if chosen == "" {
		return t.models.providers()
	}
	provider, ok := t.models.catalog.Lookup(chosen)
	if !ok || !t.models.available(chosen) {
		return nil
	}
	return []plan.Provider{provider}
}

func (t *companyService) planningModelAllowed(id string) bool {
	return slices.ContainsFunc(t.planningProviders(), func(p plan.Provider) bool { return p.ID == id })
}

func (room *agentRoom) chooseConnection(id string, expected *string, targetVersion *string) int {
	room.models.writes.Lock()
	defer room.models.writes.Unlock()
	room.mu.Lock()
	defer room.mu.Unlock()
	if room.models.catalog == nil {
		return 500
	}
	if expected != nil {
		current, err := readConnection(room.store, room.agent)
		if err != nil {
			return 500
		}
		if current != *expected {
			return 409
		}
	}
	if targetVersion != nil {
		if expected == nil {
			return 409
		}
		if *targetVersion == "" {
			return 409
		}
		choices := room.models.endpointChoices()
		choice, ok := choices[id]
		if !ok || choice.Version != *targetVersion {
			return 409
		}
	}
	if _, ok := room.models.catalog.Lookup(id); !ok {
		return 404
	}
	if !room.models.available(id) {
		return 409
	}
	data, _ := json.Marshal(connectionChoice{Provider: id})
	if err := room.store.WriteFile(connectionFile(room.agent), data); err != nil {
		return 507
	}
	room.selectedProvider = id
	for ch, watched := range room.connectionWatchers {
		if watched != id {
			close(ch)
			delete(room.connectionWatchers, ch)
		}
	}
	return 204
}
