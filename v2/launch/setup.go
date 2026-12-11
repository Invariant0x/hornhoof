package main

import (
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/companyname"
	"io"
	"io/fs"
	"net"
	"net/http"
	"os"
	"slices"
	"strings"
	"sync"
)

type projectStore interface {
	ReadPrefix(string, int64) ([]byte, error)
	CopyTo(string, io.Writer) error
	CopyFrom(string, io.Reader) error
	Exists(string) (bool, error)
	ReadFile(string) ([]byte, error)
	WriteFile(string, []byte) error
}

type startingScene struct {
	World    string `json:"world"`
	Scenario string `json:"scenario,omitempty"`
}
type companySetup struct {
	Name     string `json:"name"`
	Template string `json:"template,omitempty"`
	startingScene
}
type company struct {
	ID        string   `json:"id"`
	Buildings []string `json:"buildings"`
	companySetup
}
type setupState struct {
	SuggestedName string         `json:"suggestedName,omitempty"`
	Company       *company       `json:"company"`
	Previous      *startingScene `json:"previous,omitempty"`
}

// Earlier clients supplied a separate scene. New companies derive the complete start from their template.
func buildingsFor(input companySetup) ([]string, bool) {
	for _, pack := range packs {
		if pack.ID != input.World {
			continue
		}
		if input.Scenario == "" {
			start, ok := pack.Starts[input.Template]
			return start.Buildings, ok
		}
		for _, scene := range pack.Scenarios {
			if scene.ID == input.Scenario {
				return scene.Buildings, true
			}
		}
	}
	return nil, false
}

func localRequest(r *http.Request) bool {
	host := r.Host
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	origin := r.Header.Get("Origin")
	return (host == "127.0.0.1" || host == "localhost" || host == "::1") && (origin == "" || origin == "http://"+r.Host)
}

func readState(store projectStore) (setupState, error) {
	var c company
	raw, err := store.ReadFile("company.json")
	if err == nil {
		if err = json.Unmarshal(raw, &c); err != nil {
			return setupState{}, err
		}
		buildings, ok := buildingsFor(c.companySetup)
		if c.ID == "" || c.Name == "" || !ok {
			return setupState{}, errors.New("invalid company record")
		}
		if c.Buildings == nil {
			c.Buildings = append([]string{}, buildings...)
		}
		return setupState{Company: &c}, nil
	}
	if !errors.Is(err, fs.ErrNotExist) {
		return setupState{}, err
	}
	// Earlier projects may have chosen a scene before companies had names.
	raw, err = store.ReadFile("start.json")
	if errors.Is(err, fs.ErrNotExist) {
		return setupState{}, nil
	}
	if err != nil {
		return setupState{}, err
	}
	var previous startingScene
	if err = json.Unmarshal(raw, &previous); err != nil {
		return setupState{}, nil
	}
	if _, ok := buildingsFor(companySetup{startingScene: previous}); previous.Scenario != "" && ok {
		return setupState{Previous: &previous}, nil
	}
	return setupState{}, nil
}

func createCompany(store projectStore, setup companySetup) (*company, error) {
	var id [16]byte
	if _, err := rand.Read(id[:]); err != nil {
		return nil, err
	}
	id[6] = id[6]&0x0f | 0x40
	id[8] = id[8]&0x3f | 0x80
	buildings, _ := buildingsFor(setup)
	c := company{ID: fmt.Sprintf("%x-%x-%x-%x-%x", id[:4], id[4:6], id[6:8], id[8:10], id[10:]), companySetup: setup, Buildings: append([]string{}, buildings...)}
	data, err := json.Marshal(c)
	if err == nil {
		err = store.WriteFile("company.json", data)
	}
	return &c, err
}

func readSetup(w http.ResponseWriter, r *http.Request) (companySetup, bool) {
	var input companySetup
	kind, _, _ := strings.Cut(r.Header.Get("Content-Type"), ";")
	if strings.TrimSpace(kind) != "application/json" {
		http.Error(w, "Expected JSON", 415)
		return input, false
	}
	d := json.NewDecoder(http.MaxBytesReader(w, r.Body, 4096))
	d.DisallowUnknownFields()
	if err := d.Decode(&input); err != nil || !errors.Is(d.Decode(&struct{}{}), io.EOF) {
		http.Error(w, "Invalid company data", 400)
		return input, false
	}
	input.Name = strings.TrimSpace(input.Name)
	_, validStart := buildingsFor(input)
	if !companyname.Valid(input.Name) || !validStart {
		http.Error(w, "Enter a name and choose a company type for this world", 400)
		return input, false
	}
	if !slices.ContainsFunc(companyTemplates, func(t companyTemplate) bool { return t.Key == input.Template }) {
		http.Error(w, "Unknown company template", 400)
		return input, false
	}
	return input, true
}

func routes(store projectStore, proof string) http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/", serve)
	mux.HandleFunc("GET /{$}", func(w http.ResponseWriter, r *http.Request) {
		if localRequest(r) {
			state, err := readState(store)
			if err == nil && state.Company != nil {
				for _, p := range packs {
					if p.ID != state.Company.World {
						continue
					}
					resource := "/ui/runtime/schematic.js"
					if p.Engine {
						resource = "/worlds/" + p.ID + "/art/runtime/world.js"
					}
					w.Header().Add("Link", "<"+resource+">; rel=modulepreload")
					break
				}
				w.Header().Add("Link", "</ui/runtime/chrome.css>; rel=preload; as=style")
				w.Header().Add("Link", "</api/company>; rel=preload; as=fetch; crossorigin")
				w.Header().Add("Link", "</api/orchestrator>; rel=preload; as=fetch; crossorigin")
				for _, link := range entryLinks {
					w.Header().Add("Link", link)
				}
			}
		}
		serve(w, r)
	})
	models := &agentModels{}
	sessions := &agentSessions{store: store, models: models, secret: proof}
	mux.HandleFunc("/internal/model/", sessions.gateway)
	models.onChange = sessions.discard
	room := &agentRoom{store: store, models: models, sessions: sessions}
	mux.HandleFunc("/api/orchestrator", room.serve)
	mux.HandleFunc("/api/orchestrator/terminal", room.terminal)
	planRoutes(mux, store, proof, models)
	var creation sync.Mutex
	mux.HandleFunc("/api/company", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		if !localRequest(r) {
			http.Error(w, "Forbidden", 403)
			return
		}
		var input companySetup
		switch r.Method {
		case http.MethodGet:
		case http.MethodPost:
			var ok bool
			if input, ok = readSetup(w, r); !ok {
				return
			}
			// One company owns the project even when two browser tabs finish together.
			creation.Lock()
			defer creation.Unlock()
		default:
			w.Header().Set("Allow", "GET, POST")
			http.Error(w, "Method not allowed", 405)
			return
		}
		state, err := readState(store)
		if err != nil {
			http.Error(w, "Could not read the company", 500)
			return
		}
		if state.Company == nil && r.Method == http.MethodGet {
			state.SuggestedName = os.Getenv("HORNHOOF_PROJECT_NAME")
		}
		status := 200
		if r.Method == http.MethodPost {
			switch {
			case state.Company == nil:
				if !slices.ContainsFunc(packs, func(p worldPack) bool { return p.ID == input.World && p.Availability == "" }) {
					http.Error(w, "This world is coming soon", 409)
					return
				}
				c, err := createCompany(store, input)
				if err != nil {
					http.Error(w, "Could not create the company", 500)
					return
				}
				state = setupState{Company: c}
				status = 201
			case state.Company.companySetup != input:
				http.Error(w, "This project already has a company", 409)
				return
			}
		}
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(status)
		json.NewEncoder(w).Encode(state)
	})
	return mux
}
