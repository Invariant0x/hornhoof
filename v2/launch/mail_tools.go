package main

func mailTools() []any {
	return []any{toolSchema("directory", "List agent IDs to address a company letter."), toolSchema("send", "Deliver a letter. Reuse the delivery ID on retry.", "to", "id", "text"), toolSchema("inbox", "Check your own mailbox. Reading keeps letters unread until acknowledged."), toolSchema("read", "Acknowledge one letter in your own mailbox.", "id")}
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
		_ = t.deliverGoals(d)
		return t.room(agent).mail.pull()
	case "read":
		return t.room(agent).mail.mark(false, []string{args.ID})
	default:
		return nil, 405
	}
}
