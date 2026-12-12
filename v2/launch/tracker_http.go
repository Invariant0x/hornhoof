package main

import (
	"errors"
	"net/http"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"
)

type goalRow struct {
	tracker.Goal
	tracker.Status
	CanReport bool `json:"canReport"`
}
type trackerView struct {
	Version   int             `json:"version"`
	Goals     []goalRow       `json:"goals"`
	CanManage bool            `json:"canManage"`
	Agents    []teamAgent     `json:"agents,omitempty"`
	Providers []plan.Provider `json:"providers,omitempty"`
}

func trackerStatus(e error) int {
	status := 500
	switch {
	case errors.Is(e, tracker.Invalid):
		status = 400
	case errors.Is(e, tracker.Conflict):
		status = 409
	case errors.Is(e, tracker.Missing):
		status = 404
	case errors.Is(e, tracker.Denied):
		status = 403
	}
	return status
}
func trackerError(w http.ResponseWriter, e error) { result(w, trackerStatus(e), nil) }
func (t *companyService) deliverGoals(agent teamAgent) error {
	return t.goals.Deliver(agent.ID, func(g tracker.Goal) bool {
		title := []rune(g.Title)
		text := "Goal " + g.ID + " · round " + g.Round() + " · " + string(title[:min(120, len(title))]) + "\nCheck tracker_assigned_goals for work still needed in this round. Use its round when submitting the result with tracker_report_goal."
		_, status := t.room(agent).mail.send("goal/"+g.ID+"/"+g.Round(), text, mailParty{Kind: "hornhoof", ID: "tracker", Name: "Hornhoof"})
		return status < 300
	})
}
func (t *companyService) boardView(b tracker.Board, who person, d directory) trackerView {
	v := trackerView{Version: b.Version, CanManage: who.Owner, Goals: []goalRow{}}
	if who.Owner {
		for _, a := range d.Agents {
			if a.owner == "" {
				v.Agents = append(v.Agents, a)
			}
		}
		room := t.room(teamAgent{ID: "orchestrator"})
		for _, p := range t.models.providers() {
			if room.connectionAllowed(p.ID) {
				v.Providers = append(v.Providers, p)
			}
		}
	}
	progress := b.Progress()
	for _, g := range b.Goals {
		a, ok := d.agent(g.Assignee)
		responsible := ok && who.allowed(a)
		if !who.Owner && !responsible {
			g.Result = ""
			g.Reviews = nil
			g.Assignee = ""
		}
		s := progress[g.ID]
		v.Goals = append(v.Goals, goalRow{g, s, (who.Owner || responsible) && (s.State == "ready" || s.State == "assigned" || s.State == "revision") && g.Criterion != ""})
	}
	return v
}
func (t *companyService) trackerRequest(w http.ResponseWriter, r *http.Request, who person, d directory) {
	if strings.HasSuffix(r.URL.Path, "/plan") {
		if !who.Owner {
			result(w, 403, nil)
			return
		}
		t.proposeGoal(w, r)
		return
	}
	var b tracker.Board
	var err error
	switch r.Method {
	case "GET":
		b, err = t.goals.Read()
	case "POST":
		var c tracker.Change
		if !decode(w, r, &c) {
			return
		}
		if !who.Owner {
			if c.Action != "report" {
				result(w, 403, nil)
				return
			}
			board, e := t.goals.Read()
			if e != nil {
				trackerError(w, e)
				return
			}
			g := board.Find(c.Goal)
			if g == nil {
				result(w, 403, nil)
				return
			}
			a, ok := d.agent(g.Assignee)
			if !ok || !who.allowed(a) {
				result(w, 403, nil)
				return
			}
		}
		if c.Action == "assign" {
			a, ok := d.agent(c.Assignee)
			if !ok || a.owner != "" {
				result(w, 400, nil)
				return
			}
		}
		b, err = t.goals.Apply(c, "")
		if err == nil {
			if g := b.Find(c.Goal); g != nil && g.Pending {
				if agent, ok := d.agent(g.Assignee); ok && t.deliverGoals(agent) == nil {
					b, err = t.goals.Read()
				}
			}
		}
	default:
		result(w, 405, nil)
		return
	}
	if err != nil {
		trackerError(w, err)
		return
	}

	result(w, 200, t.boardView(b, who, d))
}
