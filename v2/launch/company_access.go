package main

import (
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"net/mail"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/bcrypt"
)

type person struct {
	ID         string `json:"id"`
	Name       string `json:"name"`
	Email      string `json:"email"`
	Department string `json:"department,omitempty"`
	Owner      bool   `json:"owner,omitempty"`
}
type account struct {
	Person person
	Hash   []byte
}
type invitation struct {
	Email, Department string
	Expires           time.Time
}
type loginSession struct {
	Person  string
	Expires time.Time
}
type teamRecords struct {
	Personal    map[string]department
	Accounts    map[string]account
	Invites     map[string]invitation
	Sessions    map[string]loginSession
	Departments []department
	Shares      map[string]connectionGrant `json:"shares,omitempty"`
}
type teamAccess struct {
	disk projectStore
	mu   sync.Mutex
	// Password verification has a fixed per-project budget, including attempts at unknown accounts.
	loginMu  sync.Mutex
	failures map[string]int
	attempts int
	window   time.Time
}

func digestToken(token string) string {
	h := sha256.Sum256([]byte(token))
	return hex.EncodeToString(h[:])
}
func validEmail(s string) bool {
	a, e := mail.ParseAddress(s)
	return e == nil && a.Address == s && len(s) <= 254
}
func goodPassword(s string) bool { return len(s) >= 12 && len(s) <= 72 }
func (a *teamAccess) read() (teamRecords, error) {
	t := teamRecords{Accounts: map[string]account{}, Invites: map[string]invitation{}, Sessions: map[string]loginSession{}}
	data, err := a.disk.ReadFile("company-access.json")
	if errors.Is(err, fs.ErrNotExist) {
		return t, nil
	}
	if err == nil {
		err = json.Unmarshal(data, &t)
	}
	return t, err
}
func (a *teamAccess) save(t teamRecords) error {
	data, err := json.Marshal(t)
	if err != nil {
		return err
	}
	return a.disk.WriteFile("company-access.json", data)
}
func (a *teamAccess) owner(email, password, name string) int {
	email = strings.ToLower(strings.TrimSpace(email))
	if !validEmail(email) || !goodPassword(password) {
		return 400
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return 500
	}
	if len(t.Accounts) > 0 {
		x, ok := t.Accounts[email]
		if !ok || !x.Person.Owner || bcrypt.CompareHashAndPassword(x.Hash, []byte(password)) != nil {
			return 409
		}
		return 200
	}
	hash, e := bcrypt.GenerateFromPassword([]byte(password), bcrypt.DefaultCost)
	if e != nil {
		return 500
	}
	t.Accounts[email] = account{person{ID: "owner", Name: name, Email: email, Owner: true}, hash}
	if a.save(t) != nil {
		return 507
	}
	return 201
}
func (a *teamAccess) invite(email, dep string, allowed bool) (string, int) {
	email = strings.ToLower(strings.TrimSpace(email))
	if !allowed || !validEmail(email) {
		return "", 400
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return "", 500
	}
	if len(t.Accounts) == 0 {
		return "", 409
	}
	if _, ok := t.Accounts[email]; ok {
		return "", 409
	}
	now := time.Now()
	for k, i := range t.Invites {
		if i.Email == email || !i.Expires.After(now) {
			delete(t.Invites, k)
		}
	}
	token := rand.Text()
	t.Invites[digestToken(token)] = invitation{email, dep, now.Add(48 * time.Hour)}
	if a.save(t) != nil {
		return "", 507
	}
	return token, 201
}

// Both entry paths reserve an attempt under loginMu before changing membership.
func (a *teamAccess) checkLoginBudget(email string) int {
	if time.Since(a.window) > time.Minute {
		a.window = time.Now()
		a.failures = map[string]int{}
		a.attempts = 0
	}
	if a.attempts >= 60 || a.failures[email] >= 6 {
		return 429
	}
	a.attempts++
	return 0
}

// With loginMu and mu held, commit the membership and its first session together.
func (a *teamAccess) openSession(t teamRecords, email string) (string, int) {
	token := rand.Text()
	now := time.Now()
	for key, s := range t.Sessions {
		if !s.Expires.After(now) {
			delete(t.Sessions, key)
		}
	}
	t.Sessions[digestToken(token)] = loginSession{t.Accounts[email].Person.ID, now.Add(24 * time.Hour)}
	if a.save(t) != nil {
		return "", 507
	}
	delete(a.failures, email)
	return token, 200
}

func (a *teamAccess) acceptInvitation(token, email, password, name string) (string, int) {
	email = strings.ToLower(strings.TrimSpace(email))
	name = strings.TrimSpace(name)
	if !goodPassword(password) || name == "" || len(name) > 160 || len(token) > 128 {
		return "", 400
	}
	a.loginMu.Lock()
	defer a.loginMu.Unlock()
	if code := a.checkLoginBudget(email); code != 0 {
		return "", code
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return "", 500
	}
	k := digestToken(token)
	i, ok := t.Invites[k]
	if !ok || i.Email != email || !i.Expires.After(time.Now()) {
		return "", 403
	}
	if _, exists := t.Accounts[email]; exists {
		return "", 409
	}
	hash, e := bcrypt.GenerateFromPassword([]byte(password), bcrypt.DefaultCost)
	if e != nil {
		return "", 500
	}
	t.Accounts[email] = account{person{ID: rand.Text(), Name: name, Email: email, Department: i.Department}, hash}
	delete(t.Invites, k)
	return a.openSession(t, email)
}

const sessionCookie = "__Host-hornhoof"

func (a *teamAccess) login(email, password string) (string, int) {
	email = strings.ToLower(strings.TrimSpace(email))
	if !goodPassword(password) || !validEmail(email) {
		return "", 401
	}
	a.loginMu.Lock()
	defer a.loginMu.Unlock()
	if code := a.checkLoginBudget(email); code != 0 {
		return "", code
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return "", 500
	}
	x, ok := t.Accounts[email]
	hash := x.Hash
	if !ok {
		hash = []byte("$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy")
	}
	if bcrypt.CompareHashAndPassword(hash, []byte(password)) != nil || !ok {
		a.failures[email]++
		return "", 401
	}
	return a.openSession(t, email)
}

func (a *teamAccess) viewer(r *http.Request) (person, bool) {
	cookie, e := r.Cookie(sessionCookie)
	if e != nil || len(cookie.Value) > 128 {
		return person{}, false
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return person{}, false
	}
	s, ok := t.Sessions[digestToken(cookie.Value)]
	if !ok || !s.Expires.After(time.Now()) {
		return person{}, false
	}
	for _, p := range t.Accounts {
		if p.Person.ID == s.Person {
			return p.Person, true
		}
	}
	return person{}, false
}
func (a *teamAccess) logout(r *http.Request) error {
	cookie, e := r.Cookie(sessionCookie)
	if e != nil {
		return nil
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return e
	}
	delete(t.Sessions, digestToken(cookie.Value))
	return a.save(t)
}

type department struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}
type teamAgent struct {
	owner      string
	ID         string `json:"id"`
	Name       string `json:"name"`
	Department string `json:"department,omitempty"`
}
type directory struct {
	Departments []department `json:"departments"`
	Agents      []teamAgent  `json:"agents"`
}

func (d directory) agent(id string) (teamAgent, bool) {
	for _, a := range d.Agents {
		if a.ID == id {
			return a, true
		}
	}
	return teamAgent{}, false
}
func (d directory) hasDepartment(id string) bool {
	for _, p := range d.Departments {
		if p.ID == id {
			return true
		}
	}
	return false
}
func (p person) allowed(agent teamAgent) bool {
	if agent.owner != "" {
		return p.ID == agent.owner
	}
	return p.Owner || p.Department != "" && p.Department == agent.Department
}
func (a *teamAccess) directory(c *company) (directory, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return directory{}, e
	}
	return roster(c, t), nil
}
func roster(c *company, t teamRecords) directory {
	d := directory{Departments: []department{}, Agents: []teamAgent{{ID: "orchestrator", Name: "Orchestrator"}}}
	seen := map[string]bool{}
	for _, id := range c.Buildings {
		if id == "product" || seen[id] {
			continue
		}
		seen[id] = true
		d.Departments = append(d.Departments, department{id, strings.ReplaceAll(id, "_", " ")})
	}
	d.Departments = append(d.Departments, t.Departments...)
	for _, dep := range d.Departments {
		d.Agents = append(d.Agents, teamAgent{ID: "head-" + dep.ID, Name: dep.Name, Department: dep.ID})
	}
	for person, assistant := range t.Personal {
		d.Agents = append(d.Agents, teamAgent{ID: assistant.ID, Name: assistant.Name, owner: person})
	}
	return d
}
func (a *teamAccess) addDepartment(name string) (department, int) {
	name = strings.TrimSpace(name)
	if name == "" || len(name) > 160 {
		return department{}, 400
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return department{}, 500
	}
	dep := department{"dept-" + strings.ToLower(rand.Text()), name}
	t.Departments = append(t.Departments, dep)
	if a.save(t) != nil {
		return department{}, 507
	}
	return dep, 201
}

func (a *teamAccess) personalAgent(p person, name string) (teamAgent, int) {
	name = strings.TrimSpace(name)
	if name == "" || len(name) > 160 {
		return teamAgent{}, 400
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	t, e := a.read()
	if e != nil {
		return teamAgent{}, 500
	}
	if t.Personal == nil {
		t.Personal = map[string]department{}
	}
	if _, exists := t.Personal[p.ID]; exists {
		return teamAgent{}, 409
	}
	agent := teamAgent{ID: "personal-" + strings.ToLower(rand.Text()), Name: name, owner: p.ID}
	t.Personal[p.ID] = department{agent.ID, agent.Name}
	if a.save(t) != nil {
		return teamAgent{}, 507
	}
	return agent, 201
}
