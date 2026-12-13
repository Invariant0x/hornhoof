package main

import (
	"crypto/hmac"
	"encoding/json"
	"io"
	"net/http"
	"strconv"
	"strings"
	"sync"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/tracker"
)

type companyService struct {
	goals      tracker.Store
	planning   chan struct{}
	disk       projectStore
	proof      string
	models     *agentModels
	access     teamAccess
	usageCache usageCache

	link   publicLink
	mu     sync.Mutex
	rooms  map[string]*agentRoom
	binary agentBinary
}

type application struct {
	local *http.ServeMux
	team  *companyService
}

func (t *companyService) room(agent teamAgent) *agentRoom {
	t.mu.Lock()
	defer t.mu.Unlock()
	if r := t.rooms[agent.ID]; r != nil {
		return r
	}
	r := &agentRoom{mail: &mailbox{disk: t.disk, agent: agent.ID}, store: t.disk, models: t.models, agent: agent.ID, access: &t.access}
	if agent.ID == "orchestrator" {
		r.goals = &t.goals
	}
	prefix := ""
	if agent.ID != "orchestrator" {
		prefix = agent.ID + "-"
	}
	r.sessions = &agentSessions{store: t.disk, models: t.models, secret: t.proof, agent: agent, verified: &t.binary, archives: &sessionArchives{store: t.disk, prefix: prefix, rows: make(map[string][]agentTurn), usage: &t.usageCache}}
	t.rooms[agent.ID] = r
	return r
}

func (t *companyService) discard(provider string) {
	t.mu.Lock()
	defer t.mu.Unlock()
	for _, r := range t.rooms {
		r.sessions.discard(provider)
	}
}

func decode(w http.ResponseWriter, r *http.Request, v any) bool {
	if r.Header.Get("Content-Type") != "application/json" {
		result(w, 415, nil)
		return false
	}
	dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, 32768))
	dec.DisallowUnknownFields()
	if dec.Decode(v) != nil || dec.Decode(&struct{}{}) != io.EOF {
		result(w, 400, nil)
		return false
	}
	return true
}

func (t *companyService) company(w http.ResponseWriter) (*company, bool) {
	state, e := readState(t.disk)
	if e != nil {
		result(w, 500, nil)
		return nil, false
	}
	if state.Company == nil {
		result(w, 409, nil)
		return nil, false
	}
	return state.Company, true
}

func (t *companyService) local(w http.ResponseWriter, r *http.Request) {
	if !localRequest(r) || (r.Method != "GET" && r.Header.Get("Origin") != "http://"+r.Host) {
		result(w, 403, nil)
		return
	}
	if r.URL.Path == "/api/company/access" && r.Method == "DELETE" {
		t.configureLink(w, r, nil)
		return
	}
	t.teamRequest(w, r, person{ID: "owner", Name: "Owner", Owner: true}, true)
}

func (t *companyService) teamRequest(w http.ResponseWriter, r *http.Request, who person, local bool) {
	c, ok := t.company(w)
	if !ok {
		return
	}
	d, e := t.access.directory(c)
	if e != nil {
		result(w, 500, nil)
		return
	}
	if r.URL.Path == "/api/team/tracker" || r.URL.Path == "/api/team/tracker/plan" {
		t.trackerRequest(w, r, who, d)
		return
	}
	if r.URL.Path == "/api/team/connections" || strings.HasPrefix(r.URL.Path, "/api/team/connections/") {
		if !local || !who.Owner {
			result(w, 403, nil)
			return
		}
		t.controlConnection(w, r, d, who.Name)
		return
	}
	if strings.HasPrefix(r.URL.Path, "/api/agents/") {
		t.agentRequest(w, r, c, d, who, local)
		return
	}
	switch r.URL.Path {
	case "/api/team":
		if r.Method != "GET" {
			result(w, 405, nil)
			return
		}
		visible := []teamAgent{}
		hasPersonal := false
		for _, a := range d.Agents {
			if who.allowed(a) {
				visible = append(visible, a)
				if a.owner == who.ID {
					hasPersonal = true
				}
			}
		}
		result(w, 200, map[string]any{"person": who, "departments": d.Departments, "agents": visible, "hasPersonalAgent": hasPersonal, "local": local, "link": t.link.status()})
		return
	case "/api/team/agents":
		if r.Method != "POST" {
			result(w, 405, nil)
			return
		}
		var in struct{ Name string }
		if !decode(w, r, &in) {
			return
		}
		agent, status := t.access.personalAgent(who, in.Name)
		result(w, status, agent)
		return
	case "/api/team/invitations":
		if !who.Owner {
			result(w, 403, nil)
			return
		}
		if r.Method != "POST" {
			result(w, 405, nil)
			return
		}
		var in struct{ Email, Department string }
		if !decode(w, r, &in) {
			return
		}
		url := t.link.url()
		if url == "" {
			result(w, 409, nil)
			return
		}
		code, status := t.access.invite(in.Email, in.Department, d.hasDepartment(in.Department))
		result(w, status, map[string]string{"url": url + "/invite/" + code})
		return
	case "/api/team/departments":
		if !who.Owner {
			result(w, 403, nil)
			return
		}
		if r.Method != "POST" {
			result(w, 405, nil)
			return
		}
		var in struct{ Name string }
		if !decode(w, r, &in) {
			return
		}
		dep, status := t.access.addDepartment(in.Name)
		result(w, status, dep)
		return
	case "/api/company/access":
		if !local || !who.Owner {
			result(w, 403, nil)
			return
		}
		t.configureLink(w, r, c)
		return
	}
	http.NotFound(w, r)
}

func (t *companyService) agentRequest(w http.ResponseWriter, r *http.Request, c *company, d directory, who person, local bool) {
	parts := strings.Split(strings.TrimPrefix(r.URL.Path, "/api/agents/"), "/")
	if len(parts) < 2 {
		http.NotFound(w, r)
		return
	}
	a, exists := d.agent(parts[0])
	if !exists {
		http.NotFound(w, r)
		return
	}
	if !who.allowed(a) {
		result(w, 403, nil)
		return
	}
	action := strings.Join(parts[1:], "/")
	if action == "connection" {
		t.connectionRequest(w, r, a, who, local)
		return
	}
	room := t.room(a)
	from := mailParty{Kind: "person", ID: who.ID, Name: who.Name}
	switch action {
	case "inbox":
		if r.Method == "POST" {
			var in struct{ ID, Text string }
			if !decode(w, r, &in) {
				return
			}
			l, s := room.mail.send(in.ID, in.Text, from)
			result(w, s, l)
			return
		}
		if r.Method != "GET" {
			result(w, 405, nil)
			return
		}
		_ = t.deliverGoals(a)
		lim := 50
		if v := r.URL.Query().Get("limit"); v != "" {
			lim, _ = strconv.Atoi(v)
		}
		p, s := room.mail.page(r.URL.Query().Get("before"), lim)
		result(w, s, p)
	case "inbox/read":
		if r.Method != "POST" {
			result(w, 405, nil)
			return
		}
		var in struct {
			IDs []string
			All bool
		}
		if !decode(w, r, &in) {
			return
		}
		n, s := room.mail.mark(in.All, in.IDs, false)
		result(w, s, map[string]int{"unreadCount": n})
	case "conversation":
		room.conversation(w, r, c, who.ID, local && who.Owner)
	case "terminal":
		if !local {
			result(w, 403, nil)
			return
		}
		room.terminal(w, r)
	default:
		http.NotFound(w, r)
	}
}

func (t *companyService) agentTools(scope string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		id := strings.TrimPrefix(r.URL.Path, "/internal/agent-"+scope+"/")
		if !localRequest(r) || r.Header.Get("Origin") != "" || !hmac.Equal([]byte(r.Header.Get("Authorization")), []byte("Bearer "+plan.Grant(t.proof, scope+"/"+id))) {
			result(w, 403, nil)
			return
		}
		if r.Method != "POST" {
			w.Header().Set("Allow", "POST")
			w.WriteHeader(405)
			return
		}
		c, ok := t.company(w)
		if !ok {
			return
		}
		d, e := t.access.directory(c)
		if e != nil {
			result(w, 500, nil)
			return
		}
		agent, ok := d.agent(id)
		if !ok {
			result(w, 403, nil)
			return
		}
		if scope == "tracker" {
			serveTools(w, r, scope, goalTools(agent), func(name string, args toolArgs) (any, int) { return t.goalTool(agent, name, args) })
			return
		}
		serveTools(w, r, scope, mailTools(), func(name string, args toolArgs) (any, int) { return t.callMail(agent, d, name, args) })
	}
}
