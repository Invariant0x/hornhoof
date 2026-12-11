package main

func mailTools() []any {
	return []any{toolSchema("directory", "List agent IDs to address a company letter."), toolSchema("send", "Send a direct handoff, missing input or decision request to the person’s agent who can act. Reuse the delivery ID on retry. Routine progress and results belong in the tracker.", "to", "id", "text"), toolSchema("inbox", "Check your own mailbox. Returns outstanding letters until your processing receipt is saved."), inputTool("read", "Acknowledge processed letters in one call. Supply ids or a single id.", map[string]any{"id": map[string]string{"type": "string"}, "ids": map[string]any{"type": "array", "items": map[string]string{"type": "string"}, "minItems": 1, "maxItems": 200}})}
}
func (t *companyService) callMail(agent teamAgent, d directory, name string, args toolArgs) (any, int) {
	switch name {
	case "directory":
		targets := []teamAgent{}
		for _, target := range d.Agents {
			if target.owner == "" || target.owner == agent.owner {
				targets = append(targets, target)
			}
		}
		return targets, 200
	case "send":
		target, ok := d.agent(args.To)
		if !ok || target.owner != "" && target.owner != agent.owner {
			return nil, 404
		}
		return t.room(target).mail.send(args.ID, args.Text, mailParty{Kind: "agent", ID: agent.ID, Name: agent.Name})
	case "inbox":
		// Retry pending task notices without holding up other mail on a storage error.
		_ = t.deliverGoals(agent)
		return t.room(agent).mail.pull()
	case "read":
		ids := args.IDs
		if args.ID != "" {
			if len(ids) > 0 {
				return nil, 400
			}
			ids = []string{args.ID}
		}
		return t.room(agent).mail.mark(false, ids, true)
	default:
		return nil, 405
	}
}
