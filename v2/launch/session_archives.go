package main

import (
	"encoding/json"
	"errors"
	"io/fs"
	"strings"
	"sync"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
)

// The native archive is authoritative. Idle browser polls share its immutable display rows
// until a successful checkpoint replaces the file. Project storage has one exclusive writer.
type sessionArchives struct {
	prefix string
	store  projectStore
	mu     sync.Mutex
	rows   map[string][]agentTurn
	usage  *usageCache // shared per-company cache; invalidated on Write
}

func archiveName(id string) string { return "session-" + id + ".json" }

func (a *sessionArchives) Read(id string) ([]byte, error) {
	return a.store.ReadFile(archiveName(a.prefix + id))
}

func (a *sessionArchives) Write(id string, data []byte) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	if err := a.store.WriteFile(archiveName(a.prefix+id), data); err != nil {
		return err
	}
	delete(a.rows, id)
	// Invalidate only the written archive from the shared usage cache.
	if a.usage != nil {
		a.usage.mu.Lock()
		if a.usage.entries != nil {
			delete(a.usage.entries, archiveName(a.prefix+id))
		}
		a.usage.mu.Unlock()
	}
	return nil
}

func (a *sessionArchives) history(id string) ([]agentTurn, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if turns, ok := a.rows[id]; ok {
		return turns, nil
	}
	data, err := a.Read(id)
	var turns []agentTurn
	if err == nil {
		turns, err = archiveTurns(data, id)
	}
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return nil, err
	}
	a.rows[id] = turns
	return turns, nil
}

func archiveTurns(b []byte, id string) ([]agentTurn, error) {
	var archive struct{ Messages []opencode.Message }
	if err := json.Unmarshal(b, &archive); err != nil {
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
		for _, part := range msg.Parts {
			if part.Type == "tool" && part.Tool != "" && !part.Ignored {
				turns[i].Steps = append(turns[i].Steps, part.Tool)
			}
		}
		if text != "" {
			turns[i].ReplyAt = msg.Info.Time.Completed
			if turns[i].ReplyAt == 0 {
				turns[i].ReplyAt = msg.Info.Time.Created
			}
		}
		turns[i].Reply += text
		switch {
		case msg.Failed():
			turns[i].State = "failed"
		case text != "" && msg.Info.Time.Completed > 0:
			turns[i].State = "done"
		}
	}
	return turns, nil
}
