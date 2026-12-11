package main

import (
	"encoding/json"
	"net/http"
)

type toolArgs struct {
	To, ID, Text, Title, Criterion, Round string
	IDs                                   []string
}

type rpcRequest struct {
	JSONRPC string
	ID      json.RawMessage
	Method  string
	Params  json.RawMessage
}

func serveTools(w http.ResponseWriter, r *http.Request, name string, tools []any, call func(string, toolArgs) (any, int)) {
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
		out = map[string]any{"protocolVersion": "2025-06-18", "capabilities": map[string]any{"tools": map[string]any{}}, "serverInfo": map[string]string{"name": "Hornhoof " + name, "version": "1"}}
	case "ping":
		out = map[string]any{}
	case "tools/list":
		out = map[string]any{"tools": tools}
	case "tools/call":
		var p struct {
			Name      string
			Arguments toolArgs
		}
		if json.Unmarshal(req.Params, &p) != nil {
			reply["error"] = map[string]any{"code": -32602, "message": "Invalid tool arguments"}
			break
		}
		value, status := call(p.Name, p.Arguments)
		if status == 405 {
			reply["error"] = map[string]any{"code": -32602, "message": "Unknown tool"}
			break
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
func toolSchema(name, description string, fields ...string) any {
	props := map[string]any{}
	for _, k := range fields {
		props[k] = map[string]string{"type": "string"}
	}
	return inputTool(name, description, props, fields...)
}
func inputTool(name, description string, props map[string]any, fields ...string) any {
	schema := map[string]any{"type": "object", "properties": props, "additionalProperties": false}
	if len(fields) > 0 {
		schema["required"] = fields
	}
	return map[string]any{"name": name, "description": description, "inputSchema": schema}
}
