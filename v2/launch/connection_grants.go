package main

import (
	"net/http"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

func (a *teamAccess) readSealed(id string) (string, bool) {
	data, err := a.disk.ReadFile(plan.ProfileFile(id))
	if err != nil {
		return "", false
	}
	if _, ok := plan.InspectProfile(data); !ok {
		return "", false
	}
	return digestToken(string(data)), true
}

// resolveAudience returns the effective connectionAudience for the given id.
// The caller owns the snapshot t; no locking is required.
func (a *teamAccess) resolveAudience(t teamRecords, id string) connectionAudience {
	owner := connectionAudience{Mode: "owner"}
	g, ok := t.Shares[id]
	if !ok {
		return owner
	}
	receipt, ok := a.readSealed(id)
	if !ok {
		return owner
	}
	if g.Receipt != receipt {
		return owner
	}
	return g.Audience
}

func (a *teamAccess) setConnectionAudience(id string, desired connectionAudience, d directory) int {
	a.mu.Lock()
	defer a.mu.Unlock()
	t, err := a.read()
	if err != nil {
		return 500
	}
	if !desired.valid(d) {
		return 400
	}
	if desired.Mode != "owner" {
		receipt, ok := a.readSealed(id)
		if !ok {
			return http.StatusConflict
		}
		if t.Shares == nil {
			t.Shares = map[string]connectionGrant{}
		}
		t.Shares[id] = connectionGrant{
			Audience: desired,
			Receipt:  receipt,
		}
	} else {
		delete(t.Shares, id)
	}
	if err := a.save(t); err != nil {
		return 507
	}
	return 204
}

func (a *teamAccess) connectionAudience(id string) (connectionAudience, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	t, err := a.read()
	if err != nil {
		return connectionAudience{}, err
	}
	return a.resolveAudience(t, id), nil
}

func (a *teamAccess) allAudiences(d directory) (map[string]connectionAudience, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	t, err := a.read()
	if err != nil {
		return nil, err
	}
	out := map[string]connectionAudience{}
	for id := range t.Shares {
		aud := a.resolveAudience(t, id)
		if aud.Mode == "owner" {
			continue
		}
		if !aud.valid(d) {
			continue
		}
		out[id] = aud
	}
	return out, nil
}

// authorizer returns a request-scoped permission check for actor on agent.
// The returned closure must not be called under a.mu.
func (a *teamAccess) authorizer(actor string, agent teamAgent) func(id string) bool {
	if actor == "owner" {
		return func(id string) bool { return true }
	}
	if actor == "" {
		return func(id string) bool { return false }
	}
	a.mu.Lock()
	t, err := a.read()
	a.mu.Unlock()
	if err != nil {
		return func(id string) bool { return false }
	}
	for _, acct := range t.Accounts {
		p := acct.Person
		if p.ID == actor && (agent.ID == "" || p.allowed(agent)) {
			return func(id string) bool {
				return a.resolveAudience(t, id).allows(p)
			}
		}
	}
	return func(id string) bool { return false }
}

func (a *teamAccess) canUseConnection(actor, id string) bool {
	return a.authorizer(actor, teamAgent{})(id)
}
