package main

import (
	"encoding/json"
	"net/http"
)

type rpcRequest struct {
	JSONRPC string
	ID      json.RawMessage
	Method  string
	Params  json.RawMessage
}

func (t *companyService) mailRPC(w http.ResponseWriter, r *http.Request, agent teamAgent, d directory) {
	var req rpcRequest
	if json.NewDecoder(http.MaxBytesReader(w, r.Body, 32768)).Decode(&req) != nil || req.JSONRPC != "2.0" {
		result(w, 400, nil)
		return
	}
	if len(req.ID) == 0 {
		w.WriteHeader(202)
		return
	}
	reply := map[string]any{"jsonrpc": "2.0", "id": req.ID}
	var out any
	switch req.Method {
	case "initialize":
		out = map[string]any{"protocolVersion": "2025-06-18", "capabilities": map[string]any{"tools": map[string]any{}}, "serverInfo": map[string]string{"name": "Hornhoof mail", "version": "1"}}
	case "ping":
		out = map[string]any{}
	case "tools/list":
		out = map[string]any{"tools": []any{mailSchema("directory", "List agent IDs to address a company letter."), mailSchema("send", "Deliver a letter. Reuse the delivery ID on retry.", "to", "id", "text"), mailSchema("inbox", "Check your own mailbox. Reading keeps letters unread until acknowledged."), mailSchema("read", "Acknowledge one letter in your own mailbox.", "id")}}
	case "tools/call":
		var p struct {
			Name      string
			Arguments struct{ To, ID, Text string }
		}
		if json.Unmarshal(req.Params, &p) != nil {
			reply["error"] = map[string]any{"code": -32602, "message": "Invalid tool arguments"}
			break
		}
		var value any
		status := 200
		switch p.Name {
		case "directory":
			targets := []teamAgent{}
			for _, target := range d.Agents {
				if target.owner == "" || target.owner == agent.owner {
					targets = append(targets, target)
				}
			}
			value = targets
		case "send":
			if target, ok := d.agent(p.Arguments.To); !ok || target.owner != "" && target.owner != agent.owner {
				status = 404
			} else {
				value, status = t.room(target).mail.send(p.Arguments.ID, p.Arguments.Text, mailParty{Kind: "agent", ID: agent.ID, Name: agent.Name})
			}
		case "inbox":
			value, status = t.room(agent).mail.pull()
		case "read":
			value, status = t.room(agent).mail.mark(false, []string{p.Arguments.ID})
		default:
			reply["error"] = map[string]any{"code": -32602, "message": "Unknown mail tool"}
		}
		if status >= 400 {
			value = http.StatusText(status)
		}
		encoded, _ := json.Marshal(value)
		out = map[string]any{"isError": status >= 400, "content": []any{map[string]string{"type": "text", "text": string(encoded)}}}
	default:
		reply["error"] = map[string]any{"code": -32601, "message": "Unknown method"}
	}
	if reply["error"] == nil {
		reply["result"] = out
	}
	result(w, 200, reply)
}
func mailSchema(name, description string, fields ...string) any {
	props := map[string]any{}
	for _, k := range fields {
		props[k] = map[string]string{"type": "string"}
	}
	schema := map[string]any{"type": "object", "properties": props, "additionalProperties": false}
	if len(fields) > 0 {
		schema["required"] = fields
	}
	return map[string]any{"name": name, "description": description, "inputSchema": schema}
}
