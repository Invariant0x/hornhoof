package main

import (
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"net"
	"net/http"
	"strings"
	"unicode/utf8"
)

type projectStore interface {
	ReadFile(string) ([]byte, error)
	WriteFile(string, []byte) error
}

type projectGoal struct {
	Goal string `json:"goal"`
}
type startingScene struct {
	World    string `json:"world"`
	Scenario string `json:"scenario"`
}

func routes(store projectStore) http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/", serve)
	mux.HandleFunc("/api/goal", savedRecord(store, "goal.json", func(goal *projectGoal) (int, string) {
		goal.Goal = strings.TrimSpace(goal.Goal)
		if goal.Goal == "" || utf8.RuneCountInString(goal.Goal) > 4000 {
			return 400, "Enter a goal of up to 4000 characters"
		}
		return 0, ""
	}))
	mux.HandleFunc("/api/start", savedRecord(store, "start.json", func(scene *startingScene) (int, string) {
		if !knownScene(*scene) {
			return 400, "Choose a scenario in the selected world"
		}
		var goal projectGoal
		if err := readRecord(store, "goal.json", &goal); err != nil {
			return 500, "Could not read the project goal"
		}
		if goal.Goal == "" {
			return 409, "Save the project goal first"
		}
		return 0, ""
	}))
	return mux
}

func knownScene(scene startingScene) bool {
	for _, pack := range packs {
		if pack.ID == scene.World {
			for _, s := range pack.Scenarios {
				if s.ID == scene.Scenario {
					return true
				}
			}
		}
	}
	return false
}

func readRecord(store projectStore, name string, value any) error {
	data, err := store.ReadFile(name)
	if errors.Is(err, fs.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	return json.Unmarshal(data, value)
}

func localRequest(r *http.Request) bool {
	host := r.Host
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	origin := r.Header.Get("Origin")
	return (host == "127.0.0.1" || host == "localhost" || host == "::1") && (origin == "" || origin == "http://"+r.Host)
}

func savedRecord[T any](store projectStore, file string, validate func(*T) (int, string)) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		if !localRequest(r) {
			http.Error(w, "Forbidden", 403)
			return
		}
		var value T
		switch r.Method {
		case http.MethodGet:
			if err := readRecord(store, file, &value); err != nil {
				http.Error(w, "Could not read project data", 500)
				return
			}
		case http.MethodPut:
			kind, _, _ := strings.Cut(r.Header.Get("Content-Type"), ";")
			if strings.TrimSpace(kind) != "application/json" {
				http.Error(w, "Expected JSON", 415)
				return
			}
			decoder := json.NewDecoder(http.MaxBytesReader(w, r.Body, 32<<10))
			decoder.DisallowUnknownFields()
			if err := decoder.Decode(&value); err != nil || !errors.Is(decoder.Decode(&struct{}{}), io.EOF) {
				http.Error(w, "Invalid project data", 400)
				return
			}
			if code, message := validate(&value); code != 0 {
				http.Error(w, message, code)
				return
			}
			data, err := json.Marshal(value)
			if err != nil || store.WriteFile(file, data) != nil {
				http.Error(w, "Could not save project data", 500)
				return
			}
		default:
			w.Header().Set("Allow", "GET, PUT")
			http.Error(w, "Method not allowed", 405)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(value)
	}
}
