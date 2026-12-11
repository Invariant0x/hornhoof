package main

import "github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"

func goalTools(agent teamAgent) []any {
	tools := []any{
		toolSchema("assigned_goals", "Read the tracker goals currently assigned to you and their acceptance criteria."),
		toolSchema("report_goal", "Submit evidence or a deliverable for your assigned goal. The owner reviews it.", "id", "round", "text"),
	}
	if agent.ID == "orchestrator" {
		tools = append(tools, toolSchema("company_plan", "Read the current company goal, milestones and accepted progress."), toolSchema("company_goal", "Save the company's first goal when the owner gives you their intended outcome and acceptance criterion. Return its stable ID. Confirm an unclear goal with the owner.", "title", "criterion"))
	}
	return tools
}
func (t *companyService) goalTool(a teamAgent, name string, args toolArgs) (any, int) {
	b, err := t.goals.Read()
	if err != nil {
		return nil, 500
	}
	switch name {
	case "assigned_goals":
		type assignment struct {
			tracker.Goal
			Round string `json:"round"`
		}
		assigned := []assignment{}
		for _, g := range b.Goals {
			if g.Assignee == a.ID && !g.Accepted && g.Result == "" {
				assigned = append(assigned, assignment{g, g.Round()})
			}
		}
		return assigned, 200
	case "report_goal":
		_, err = t.goals.Apply(tracker.Change{Action: "report", Goal: args.ID, Result: args.Text, Round: args.Round}, a.ID)
	case "company_plan":
		if a.ID != "orchestrator" {
			return nil, 403
		}
		return struct {
			Board    tracker.Board             `json:"board"`
			Progress map[string]tracker.Status `json:"progress"`
		}{b, b.Progress()}, 200
	case "company_goal":
		if a.ID != "orchestrator" {
			return nil, 403
		}
		if len(b.Goals) > 0 {
			if b.Goals[0].Title == args.Title && b.Goals[0].Criterion == args.Criterion {
				return b.Goals[0].ID, 200
			}
			return nil, 409
		}
		b, err = t.goals.Apply(tracker.Change{Action: "create", Version: &b.Version, Step: tracker.Step{Title: args.Title, Criterion: args.Criterion}}, "")
		if err == nil {
			return b.Goals[0].ID, 200
		}
	default:
		return nil, 405
	}
	if err != nil {
		return nil, trackerStatus(err)
	}
	return args.ID, 200
}
