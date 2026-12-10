package main

import (
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"os"
	"strings"
	"unicode/utf8"
)

type projectGoal struct {
	Goal string `json:"goal"`
}

type goalStore interface {
	ReadFile(string) ([]byte, error)
	WriteFile(string, []byte) error
}

func serveGoal(store goalStore, w http.ResponseWriter, r *http.Request) {
	// The installer publishes to loopback. Validate the browser authority before reading or writing project data.
	host := r.Host
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	if host != "127.0.0.1" && host != "localhost" && host != "::1" {
		http.Error(w, "Forbidden", 403)
		return
	}
	if origin := r.Header.Get("Origin"); origin != "" && origin != "http://"+r.Host {
		http.Error(w, "Forbidden", 403)
		return
	}
	var goal projectGoal
	switch r.Method {
	case http.MethodGet:
		data, err := store.ReadFile("goal.json")
		if err != nil && !errors.Is(err, os.ErrNotExist) {
			http.Error(w, "Could not read the goal", 500)
			return
		}
		if err == nil && json.Unmarshal(data, &goal) != nil {
			http.Error(w, "Could not read the goal", 500)
			return
		}
	case http.MethodPut:
		if strings.TrimSpace(strings.SplitN(r.Header.Get("Content-Type"), ";", 2)[0]) != "application/json" {
			http.Error(w, "Expected JSON", 415)
			return
		}
		decoder := json.NewDecoder(http.MaxBytesReader(w, r.Body, 32<<10))
		decoder.DisallowUnknownFields()
		if err := decoder.Decode(&goal); err != nil || !errors.Is(decoder.Decode(&struct{}{}), io.EOF) {
			http.Error(w, "Invalid goal", 400)
			return
		}
		goal.Goal = strings.TrimSpace(goal.Goal)
		if goal.Goal == "" || utf8.RuneCountInString(goal.Goal) > 4000 {
			http.Error(w, "Enter a goal of up to 4000 characters", 400)
			return
		}
		b, _ := json.Marshal(goal)
		if err := store.WriteFile("goal.json", b); err != nil {
			http.Error(w, "Could not save the goal", http.StatusInternalServerError)
			return
		}
	default:
		w.Header().Set("Allow", "GET, PUT")
		http.Error(w, "Method not allowed", 405)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(goal)
}
