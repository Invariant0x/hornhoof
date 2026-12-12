package main

import (
	"context"
	"encoding/json"
	"net/http"
	"unicode/utf8"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"
)

func (t *companyService) proposeGoal(w http.ResponseWriter, r *http.Request) {
	if r.Method != "POST" {
		result(w, 405, nil)
		return
	}
	var in struct {
		Goal, Provider, Language, Clarification string
		Version                                 *int
	}
	if !decode(w, r, &in) {
		return
	}
	if len(in.Language) > 40 || utf8.RuneCountInString(in.Clarification) > 2000 {
		result(w, 400, nil)
		return
	}
	b, err := t.goals.Read()
	if err != nil {
		trackerError(w, err)
		return
	}
	g := b.Find(in.Goal)
	if g == nil {
		result(w, 404, nil)
		return
	}
	if in.Version == nil || *in.Version != b.Version || b.Progress()[g.ID].State != "ready" {
		result(w, 409, nil)
		return
	}
	m, ok := t.models.get(in.Provider)
	if !ok || !t.room(teamAgent{ID: "orchestrator"}).connectionAllowed(in.Provider) {
		result(w, 409, nil)
		return
	}
	select {
	case t.planning <- struct{}{}:
		defer func() { <-t.planning }()
	default:
		result(w, 429, nil)
		return
	}
	var ancestors []string
	for parent := b.Find(g.Parent); parent != nil; parent = b.Find(parent.Parent) {
		ancestors = append(ancestors, parent.Title)
	}
	task, _ := json.Marshal(map[string]any{"language": in.Language, "goal": g.Step, "ancestorsNearestFirst": ancestors, "clarification": in.Clarification})
	proposal, status := runPlanner(r.Context(), m, agentClient(in.Provider), string(task))
	if status != 200 {
		result(w, status, nil)
		return
	}
	result(w, 200, map[string]any{"version": b.Version, "proposal": proposal})
}
func runPlanner(ctx context.Context, m modelConnection, client *http.Client, input string) (tracker.Proposal, int) {
	text, status := m.complete(ctx, client, tracker.Instructions, input, 1400)
	if status != 200 {
		return tracker.Proposal{}, status
	}
	p, err := tracker.ParseProposal(text)
	if err != nil {
		return tracker.Proposal{}, 502
	}
	return p, 200
}
