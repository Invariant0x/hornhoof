package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type modelConnection struct {
	BaseURL  string `json:"baseUrl"`
	Protocol string `json:"protocol"`
	Model    string `json:"model"`
	Key      string `json:"key"`
	revision string
}

func (m *modelConnection) normalize(id string) bool {
	id = plan.ProviderID(id)
	if id == "glm" {
		m.BaseURL = "https://api.z.ai/api/anthropic"
		m.Protocol = "anthropic"
		m.Model = "glm-5.3-flash"
	}
	m.Model = strings.TrimSpace(m.Model)
	m.Key = strings.TrimSpace(m.Key)
	u, err := url.Parse(strings.TrimSpace(m.BaseURL))
	if err != nil || u.Hostname() == "" || u.User != nil || u.RawQuery != "" || u.Fragment != "" {
		return false
	}
	local := id == plan.LocalModel
	if u.Scheme != "https" && !(local && u.Scheme == "http") {
		return false
	}
	if !local && m.Key == "" || m.Model == "" || len(m.Model) > 256 || (m.Protocol != "openai" && m.Protocol != "anthropic") {
		return false
	}
	if local && (u.Hostname() == "localhost" || u.Hostname() == "127.0.0.1" || u.Hostname() == "::1") {
		port := u.Port()
		u.Host = "host.docker.internal"
		if port != "" {
			u.Host = net.JoinHostPort(u.Host, port)
		}
	}
	m.BaseURL = strings.TrimRight(u.String(), "/")
	return true
}

// Resolve once and dial the checked address. A public endpoint cannot redirect a key to a private service.
func modelTransport(local bool) *http.Transport {
	return &http.Transport{DisableKeepAlives: true, DialContext: func(ctx context.Context, network, address string) (net.Conn, error) {
		host, port, err := net.SplitHostPort(address)
		if err != nil {
			return nil, err
		}
		addrs, err := net.DefaultResolver.LookupNetIP(ctx, "ip", host)
		if err != nil {
			return nil, err
		}
		var dial net.Dialer
		for _, a := range addrs {
			a = a.Unmap()
			if !a.IsGlobalUnicast() || a.IsLinkLocalUnicast() || a.IsLoopback() || a.IsPrivate() != local || netip.MustParsePrefix("100.64.0.0/10").Contains(a) {
				continue
			}
			conn, e := dial.DialContext(ctx, network, net.JoinHostPort(a.String(), port))
			if e == nil {
				return conn, nil
			}
		}
		return nil, fmt.Errorf("model endpoint unavailable")
	}}
}

func (m modelConnection) headers(req *http.Request) {
	req.Header.Set("Content-Type", "application/json")
	if m.Protocol == "anthropic" {
		req.Header.Set("anthropic-version", "2023-06-01")
	}
	if m.Key != "" {
		if m.Protocol == "anthropic" && m.BaseURL != "https://api.z.ai/api/anthropic" {
			req.Header.Set("x-api-key", m.Key)
		} else {
			req.Header.Set("Authorization", "Bearer "+m.Key)
		}
	}
}

func (m modelConnection) completionPath() string {
	switch m.Protocol {
	case "anthropic":
		return "v1/messages"
	case "openai":
		return "chat/completions"
	}
	return ""
}

func (m modelConnection) check(ctx context.Context, client *http.Client) int {
	// Reasoning models spend output tokens on internal reasoning before producing content.
	_, status := m.complete(ctx, client, "", "Reply OK.", 256)
	return status
}
func (m modelConnection) complete(ctx context.Context, client *http.Client, system, prompt string, limit int) (string, int) {
	messages := []map[string]string{{"role": "user", "content": prompt}}
	payload := map[string]any{"model": m.Model, "max_tokens": limit}
	if system != "" {
		if m.Protocol == "anthropic" {
			payload["system"] = system
		} else {
			messages = append([]map[string]string{{"role": "system", "content": system}}, messages...)
		}
	}
	payload["messages"] = messages
	data, _ := json.Marshal(payload)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, m.BaseURL+"/"+m.completionPath(), bytes.NewReader(data))
	if err != nil {
		return "", 400
	}
	m.headers(req)
	res, err := client.Do(req)
	if err != nil {
		return "", 502
	}
	defer res.Body.Close()
	if res.StatusCode < 200 || res.StatusCode >= 300 {
		switch res.StatusCode {
		case 401, 403, 404, 429:
			return "", res.StatusCode
		}
		return "", 502
	}
	var result struct {
		Choices []struct{ Message struct{ Content string } }
		Content []struct{ Type, Text string }
	}
	b, err := io.ReadAll(io.LimitReader(res.Body, 131073))
	if err != nil || len(b) > 131072 || json.Unmarshal(b, &result) != nil {
		return "", 502
	}
	if m.Protocol == "openai" && len(result.Choices) > 0 && strings.TrimSpace(result.Choices[0].Message.Content) != "" {
		return result.Choices[0].Message.Content, 200
	}
	if m.Protocol == "anthropic" {
		for _, c := range result.Content {
			if c.Type == "text" && strings.TrimSpace(c.Text) != "" {
				return c.Text, 200
			}
		}
	}
	return "", 502
}

func (m modelConnection) sealed(id string, public []byte) ([]byte, error) {
	filename := "model-connection.json"
	data, err := json.Marshal(m)
	if plan.ProviderID(id) == "glm" {
		filename = "glm-key"
		data = []byte(m.Key + "\n")
	}
	if err != nil {
		return nil, err
	}
	var b bytes.Buffer
	gz := gzip.NewWriter(&b)
	out := tar.NewWriter(gz)
	if err = out.WriteHeader(&tar.Header{Name: filename, Size: int64(len(data)), Mode: 0600}); err != nil {
		return nil, err
	}
	if _, err = out.Write(data); err != nil {
		return nil, err
	}
	if err = out.Close(); err != nil {
		return nil, err
	}
	if err = gz.Close(); err != nil {
		return nil, err
	}
	return plan.SealBrowser(public, plan.BindProfile(id, b.Bytes()))
}

func modelRoutes(mux *http.ServeMux, store projectStore, keys map[string][]byte, models *agentModels) {
	slot := make(chan struct{}, 1)
	mux.HandleFunc("/api/model/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		if !localRequest(r) || r.Header.Get("Origin") != "http://"+r.Host {
			http.Error(w, "Forbidden", 403)
			return
		}
		if r.Method != "POST" {
			w.Header().Set("Allow", "POST")
			http.Error(w, "Method not allowed", 405)
			return
		}
		id := strings.TrimPrefix(r.URL.Path, "/api/model/")
		if plan.LoginMethod(id) != plan.ModelLogin {
			http.NotFound(w, r)
			return
		}
		if !registeredConnection(w, r, models.catalog, id) {
			return
		}
		var m modelConnection
		if r.Header.Get("Content-Type") != "application/json" || json.NewDecoder(http.MaxBytesReader(w, r.Body, 16384)).Decode(&m) != nil || !m.normalize(id) {
			http.Error(w, "Check the model settings", 400)
			return
		}
		if len(keys[plan.ProviderID(id)]) != 32 {
			http.Error(w, "Update the local project", 409)
			return
		}
		select {
		case slot <- struct{}{}:
			defer func() { <-slot }()
		default:
			http.Error(w, "Another check is running", 409)
			return
		}
		models.beginLogin(id)
		status := m.check(r.Context(), agentClient(id))
		if status != 200 {
			models.attempts.Delete(id)
			http.Error(w, "Model check failed", status)
			return
		}
		sealed, err := m.sealed(id, keys[plan.ProviderID(id)])
		models.writes.Lock()
		defer models.writes.Unlock()
		if err != nil || store.WriteFile(plan.ProfileFile(id), sealed) != nil {
			models.attempts.Delete(id)
			http.Error(w, "Could not save connection", 500)
			return
		}
		m.revision = profileRevision(sealed)
		models.set(id, m)
		models.record(id, "saved")
		w.WriteHeader(204)
	})
}
