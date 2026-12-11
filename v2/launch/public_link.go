package main

import (
	"bytes"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net"
	"net/http"
	"os"
	"os/exec"
	"regexp"
	"strings"
	"sync"
	"time"
)

const relayURL = "https://hornhoof.org/api/v1"

var slug = regexp.MustCompile("^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$")

func linkName(s string) bool { return slug.MatchString(s) && !strings.Contains(s, "--") }

type binding struct{ Name, Key string }

func (b binding) url() string {
	if b.Name == "" {
		return ""
	}
	return "https://" + b.Name + ".hornhoof.org"
}

type publicLink struct {
	mu      sync.Mutex
	disk    projectStore
	saved   binding
	cancel  context.CancelFunc
	base    string
	seal    cipher.AEAD
	readErr error
}

func (l *publicLink) init(d projectStore) {
	l.disk = d
	l.base = relayURL
	key, e := base64.StdEncoding.DecodeString(os.Getenv("HORNHOOF_LINK_WRAP_KEY"))
	if e == nil && len(key) == 32 {
		block, _ := aes.NewCipher(key)
		l.seal, _ = cipher.NewGCMWithRandomNonce(block)
	}
	raw, e := d.ReadFile("public-link.sealed")
	if errors.Is(e, fs.ErrNotExist) {
		return
	}
	if e == nil && l.seal != nil {
		var p []byte
		p, e = l.seal.Open(nil, nil, raw, nil)
		if e == nil {
			e = json.Unmarshal(p, &l.saved)
		}
	} else if e == nil {
		e = errors.New("missing link key")
	}
	if e != nil || l.saved.Name != "" && (!linkName(l.saved.Name) || len(l.saved.Key) < 16) {
		l.readErr = errors.New("invalid saved public link")
		l.saved = binding{}
	}
}
func (l *publicLink) save(b binding) error {
	raw, e := json.Marshal(b)
	if e != nil {
		return e
	}
	if e = l.disk.WriteFile("public-link.sealed", l.seal.Seal(nil, nil, raw, nil)); e == nil {
		l.saved = b
	}
	return e
}
func (l *publicLink) url() string { l.mu.Lock(); defer l.mu.Unlock(); return l.saved.url() }
func (l *publicLink) status() any { return map[string]string{"url": l.url()} }

var relayClient = http.Client{Timeout: 8 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

func (l *publicLink) relay(ctx context.Context, method, path, key string, in, out any) int {
	var body bytes.Buffer
	if in != nil {
		if json.NewEncoder(&body).Encode(in) != nil {
			return 500
		}
	}
	req, e := http.NewRequestWithContext(ctx, method, l.base+path, &body)
	if e != nil {
		return 500
	}
	if in != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if key != "" {
		req.Header.Set("Authorization", "Bearer "+key)
	}
	res, e := relayClient.Do(req)
	if e != nil {
		return 503
	}
	defer res.Body.Close()
	if res.StatusCode < 200 || res.StatusCode >= 300 {
		switch res.StatusCode {
		case 400, 404, 409, 429:
			return res.StatusCode
		}
		return 503
	}
	if out != nil && json.NewDecoder(io.LimitReader(res.Body, 32<<10)).Decode(out) != nil {
		return 502
	}
	return 200
}
func (l *publicLink) checkName(w http.ResponseWriter, r *http.Request) {
	if !localRequest(r) {
		result(w, 403, nil)
		return
	}
	if r.Method != "GET" {
		result(w, 405, nil)
		return
	}
	name := r.URL.Query().Get("name")
	if !linkName(name) {
		result(w, 400, nil)
		return
	}
	var state struct {
		Name string
		Free bool
	}
	status := l.relay(r.Context(), "GET", "/names/"+name, "", nil, &state)
	if status == 200 && state.Name != name {
		status = 502
	}
	result(w, status, map[string]bool{"free": state.Free})
}
func releaseLocalLink() error {
	req, err := http.NewRequest("DELETE", "http://127.0.0.1:8080/api/company/access", nil)
	if err != nil {
		return err
	}
	req.Header.Set("Origin", "http://127.0.0.1:8080")
	client := http.Client{Timeout: 12 * time.Second}
	res, err := client.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 204 {
		return fmt.Errorf("could not release the public address (%d)", res.StatusCode)
	}
	return nil
}
func (t *companyService) configureLink(w http.ResponseWriter, r *http.Request, c *company) {
	l := &t.link
	if r.Method == "GET" {
		result(w, 200, l.status())
		return
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if r.Method == "DELETE" {
		if l.readErr != nil {
			result(w, 500, nil)
			return
		}
		if l.saved.Name != "" {
			s := l.relay(r.Context(), "DELETE", "/bindings/"+l.saved.Name, l.saved.Key, nil, nil)
			if s != 200 && s != 404 {
				result(w, s, nil)
				return
			}
			if l.cancel != nil {
				l.cancel()
				l.cancel = nil
			}
			if l.save(binding{}) != nil {
				result(w, 507, nil)
				return
			}
		}
		result(w, 204, nil)
		return
	}
	if r.Method != "POST" {
		result(w, 405, nil)
		return
	}
	var in struct{ Name, Email, Password string }
	if !decode(w, r, &in) {
		return
	}
	if !linkName(in.Name) || !validEmail(strings.TrimSpace(in.Email)) || !goodPassword(in.Password) {
		result(w, 400, nil)
		return
	}
	if l.seal == nil || l.readErr != nil {
		result(w, 503, nil)
		return
	}
	if s := t.access.owner(in.Email, in.Password, c.Name); s >= 400 {
		result(w, s, nil)
		return
	}
	if l.saved.Name != "" && l.saved.Name != in.Name {
		result(w, 409, nil)
		return
	}
	if l.saved.Name == "" {
		var b binding
		s := l.relay(r.Context(), "POST", "/bindings", "", map[string]string{"name": in.Name}, &b)
		if s != 200 {
			result(w, s, nil)
			return
		}
		if b.Name != in.Name || len(b.Key) < 16 || len(b.Key) > 1000 {
			result(w, 502, nil)
			return
		}
		if l.save(b) != nil {
			l.relay(context.Background(), "DELETE", "/bindings/"+in.Name, b.Key, nil, nil)
			result(w, 507, nil)
			return
		}
	}
	if l.cancel == nil {
		if err := t.startLink(c.ID); err != nil {
			result(w, 503, nil)
			return
		}
	}
	result(w, 200, map[string]string{"url": l.saved.url()})
}
func (t *companyService) resumeLink() {
	l := &t.link
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.saved.Name == "" {
		return
	}
	state, e := readState(t.disk)
	if e == nil && state.Company != nil {
		if t.startLink(state.Company.ID) != nil {
			fmt.Fprintln(os.Stderr, "Public link could not start.")
		}
	}
}

// The relay reaches a separate listener whose routes are limited to signed-in participants.
func (t *companyService) startLink(companyID string) error {
	l := &t.link
	b := l.saved
	if _, err := os.Stat("/usr/local/bin/frpc"); err != nil {
		return err
	}
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		return err
	}
	f, err := os.CreateTemp("", "public-link-*.toml")
	if err != nil {
		ln.Close()
		return err
	}
	id := b.Name + "-" + companyID[:min(8, len(companyID))] + "-link"
	_, err = fmt.Fprintf(f, `serverAddr = "hornhoof.org"
serverPort = 443
loginFailExit = false
clientID = %q
transport.protocol = "wss"
transport.tls.trustedCaFile = "/etc/ssl/certs/ca-certificates.crt"
transport.heartbeatInterval = -1
transport.tcpMuxKeepaliveInterval = 10
metadatas.name = %q
metadatas.key = %q
metadatas.client = %q
[[proxies]]
name = %q
type = "http"
subdomain = %q
localIP = "127.0.0.1"
localPort = %d
`, id, b.Name, b.Key, id, b.Name, b.Name, ln.Addr().(*net.TCPAddr).Port)
	closeErr := f.Close()
	if err != nil || closeErr != nil {
		ln.Close()
		os.Remove(f.Name())
		return errors.Join(err, closeErr)
	}
	ctx, cancel := context.WithCancel(context.Background())
	server := &http.Server{Handler: t.public(b.Name + ".hornhoof.org"), ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 15 * time.Second, IdleTimeout: 60 * time.Second, MaxHeaderBytes: 32768}
	l.cancel = func() { cancel(); server.Close() }
	go server.Serve(ln)
	go func() {
		defer os.Remove(f.Name())
		for ctx.Err() == nil {
			exec.CommandContext(ctx, "/usr/local/bin/frpc", "-c", f.Name()).Run()
			select {
			case <-ctx.Done():
				return
			case <-time.After(3 * time.Second):
			}
		}
	}()
	return nil
}
