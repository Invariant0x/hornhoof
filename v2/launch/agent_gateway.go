package main

import (
	"bytes"
	"crypto/hmac"
	"encoding/json"
	"io"
	"net/http"
	"strings"
)

// Give the CLI a project-only credential. The real key stays on the verified model transport.
func (s *agentSessions) gateway(w http.ResponseWriter, r *http.Request) {
	id, path, ok := strings.Cut(strings.TrimPrefix(r.URL.Path, "/internal/model/"), "/")
	e, ready := s.models.activation(id)
	if !ok || !ready || r.Method != "POST" || !localRequest(r) || r.Header.Get("Origin") != "" {
		http.NotFound(w, r)
		return
	}
	m := e.connection
	token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
	if token == "" {
		token = r.Header.Get("x-api-key")
	}
	if !hmac.Equal([]byte(token), []byte(s.modelToken(id, e.version))) {
		http.Error(w, "Forbidden", 403)
		return
	}
	if path == "" || path != m.completionPath() {
		http.NotFound(w, r)
		return
	}
	data, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 2<<20))
	var request struct{ Model string }
	if err != nil || json.Unmarshal(data, &request) != nil || request.Model != m.Model {
		http.Error(w, "Invalid model request", 400)
		return
	}
	if cur, ok := s.models.activation(id); !ok || cur.version != e.version {
		http.Error(w, "Connection changed", 409)
		return
	}
	upstream, err := http.NewRequestWithContext(r.Context(), "POST", m.BaseURL+"/"+path, bytes.NewReader(data))
	if err != nil {
		http.Error(w, "Invalid endpoint", 400)
		return
	}
	m.headers(upstream)
	res, err := agentClient(id).Do(upstream)
	if err != nil {
		http.Error(w, "Model unavailable", 502)
		return
	}
	defer res.Body.Close()
	w.Header().Set("Content-Type", res.Header.Get("Content-Type"))
	w.WriteHeader(res.StatusCode)
	if flush, ok := w.(http.Flusher); ok {
		buf := make([]byte, 16<<10)
		for {
			n, e := res.Body.Read(buf)
			if n > 0 {
				if _, err = w.Write(buf[:n]); err != nil {
					return
				}
				flush.Flush()
			}
			if e != nil {
				return
			}
		}
	}
	io.Copy(w, res.Body)
}
