package main

import (
	"encoding/json"
	"errors"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type diskTurn struct {
	agentTurn
	Binding *connectionChoice `json:"binding,omitempty"`
}

func validateBinding(t agentTurn) error {
	if t.binding == nil {
		return nil
	}
	if t.binding.Provider != t.Provider || t.RequestedBy == "" {
		return errors.New("invalid queued choice")
	}
	if plan.LoginMethod(t.Provider) != plan.ModelLogin {
		return errors.New("invalid queued choice")
	}
	if len(t.binding.Revision) != 64 || strings.Trim(t.binding.Revision, "0123456789abcdef") != "" {
		return errors.New("invalid queued choice")
	}
	return nil
}

func encodeQueuedTurns(q []agentTurn) ([]byte, error) {
	rows := make([]diskTurn, len(q))
	for i, t := range q {
		if err := validateBinding(t); err != nil {
			return nil, err
		}
		rows[i] = diskTurn{agentTurn: t, Binding: t.binding}
	}
	return json.Marshal(rows)
}

func decodeQueuedTurns(b []byte) ([]agentTurn, error) {
	var rows []diskTurn
	if err := json.Unmarshal(b, &rows); err != nil {
		return nil, err
	}
	q := make([]agentTurn, len(rows))
	for i, row := range rows {
		t := row.agentTurn
		t.binding = row.Binding
		if err := validateBinding(t); err != nil {
			return nil, err
		}
		q[i] = t
	}
	return q, nil
}
