package main

import (
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type connectionChoice struct {
	Provider string `json:"provider"`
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

func (room *agentRoom) connection(w http.ResponseWriter, r *http.Request, who person, local bool) {
	if !local || !who.Owner {
		result(w, 403, nil)
		return
	}
	if r.Method != "PUT" {
		result(w, 405, nil)
		return
	}
	var in connectionChoice
	if !decode(w, r, &in) {
		return
	}
	result(w, room.chooseConnection(in.Provider), nil)
}

func (room *agentRoom) connectionAllowed(id string) bool {
	room.mu.Lock()
	defer room.mu.Unlock()
	if err := room.load(); err != nil {
		return false
	}
	return room.selectedProvider == "" || room.selectedProvider == id
}

func (room *agentRoom) chooseConnection(id string) int {
	room.models.writes.Lock()
	defer room.models.writes.Unlock()
	room.mu.Lock()
	defer room.mu.Unlock()
	if room.models.catalog == nil {
		return 500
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
	return 204
}
