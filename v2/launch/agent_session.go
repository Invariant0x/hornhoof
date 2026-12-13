package main

import (
	"context"
	"errors"
	"fmt"
	"os"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type agentSessions struct {
	archives *sessionArchives
	secret   string
	mu       sync.Mutex
	store    projectStore
	models   *agentModels
	verified *agentBinary
	agent    teamAgent
	live     map[string]*opencode.Session
}

func (s *agentSessions) open(ctx context.Context, id string) (*opencode.Session, error) {
	return s.openBound(ctx, id, "")
}

func (s *agentSessions) openBound(ctx context.Context, id, revision string) (*opencode.Session, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	e, ok := s.models.activation(id)
	if !ok {
		return nil, errors.New("model unavailable")
	}
	m := e.connection
	if revision != "" && m.revision != revision {
		return nil, errors.New("connection changed")
	}
	if sess := s.live[id]; sess != nil {
		if !sess.Exited() {
			return sess, nil
		}
		s.remove(id, sess)
	}
	bin, err := s.verified.get(ctx, s.store)
	if err != nil {
		return nil, err
	}
	if current, ok := s.models.activation(id); !ok || current.version != e.version {
		return nil, errors.New("connection changed")
	}
	url := "http://127.0.0.1:8080/internal/model/" + id
	if m.Protocol == "anthropic" {
		url += "/v1"
	}
	model := opencode.Model{ID: m.Model, Protocol: m.Protocol, URL: url, Key: s.modelToken(id, e.version), Agent: s.agent.Name}
	for _, scope := range []string{"mail", "tracker"} {
		model.Tools = append(model.Tools, opencode.ToolServer{Name: scope, URL: "http://127.0.0.1:8080/internal/agent-" + scope + "/" + s.agent.ID, Key: plan.Grant(s.secret, scope+"/"+s.agent.ID)})
	}
	sess, err := opencode.Open(ctx, bin, id, model, s.archives)
	if err != nil {
		return nil, err
	}
	if s.live == nil {
		s.live = make(map[string]*opencode.Session)
	}
	s.live[id] = sess
	return sess, nil
}
func (s *agentSessions) discard(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if sess := s.live[id]; sess != nil {
		s.remove(id, sess)
	}
}

func (s *agentSessions) modelToken(id, version string) string {
	return plan.Grant(s.secret, "agent-model/"+id+"/"+version)
}

func (s *agentSessions) remove(id string, sess *opencode.Session) {
	ctx, stop := context.WithTimeout(context.Background(), 2*time.Second)
	defer stop()
	muxCommand(ctx, sess, "kill-server").Run()
	sess.Stop()
	os.RemoveAll(sess.Dir)
	delete(s.live, id)
}

type agentBinary struct {
	mu   sync.Mutex
	path string
}

func (b *agentBinary) get(ctx context.Context, store projectStore) (string, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.path != "" {
		return b.path, nil
	}
	dir, err := os.MkdirTemp("", "verified-agent-")
	if err != nil {
		return "", err
	}
	b.path, err = device.Executable(ctx, store, dir, "opencode")
	if err != nil {
		os.RemoveAll(dir)
		return "", fmt.Errorf("could not prepare OpenCode: %w", err)
	}
	return b.path, nil
}
