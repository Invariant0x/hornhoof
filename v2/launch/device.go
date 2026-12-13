package main

import (
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/device"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type deviceAttempt struct {
	id, token string
	step      device.Step
	cancel    context.CancelFunc
	running   bool
}

func deviceRoutes(mux *http.ServeMux, p *planProfiles) map[string][]byte {
	store, models := p.store, p.models
	keys := map[string][]byte{}
	if err := json.Unmarshal([]byte(os.Getenv("HORNHOOF_PROFILE_PUBLIC_KEYS")), &keys); err != nil {
		keys = nil
	}
	var mu sync.Mutex
	var active *deviceAttempt
	mux.HandleFunc("/api/device/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		id := strings.TrimPrefix(r.URL.Path, "/api/device/")
		if !localRequest(r) || (r.Method == http.MethodPost && r.Header.Get("Origin") != "http://"+r.Host) {
			http.Error(w, "Forbidden", 403)
			return
		}
		if plan.LoginMethod(id) != plan.DeviceLogin {
			http.NotFound(w, r)
			return
		}
		if !registeredConnection(w, r, models.catalog, id) {
			return
		}
		mu.Lock()
		defer mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		if r.Method == http.MethodPost {
			public := keys[plan.ProviderID(id)]
			if len(public) != 32 {
				http.Error(w, "Update this project to enable browser sign-in", 409)
				return
			}
			if active != nil && active.running {
				http.Error(w, "A sign-in is already in progress", 409)
				return
			}
			ctx, cancel := context.WithTimeout(context.Background(), 20*time.Minute)
			job := &deviceAttempt{id: id, token: rand.Text(), step: device.Step{Stage: "downloading"}, cancel: cancel, running: true}
			models.beginLogin(id)
			active = job
			go func() {
				callback := func(snapshot device.RateSnapshot, archive, sealed []byte) {
					models.forget(id)
					if len(snapshot.Windows) > 0 {
						p.publishRates(id, fmt.Sprintf("%x", sha256.Sum256(sealed)), snapshot, archive)
					}
				}
				stage, err := device.Run(ctx, store, public, id, func(s device.Step) { mu.Lock(); job.step = s; mu.Unlock() }, callback)
				mu.Lock()
				defer mu.Unlock()
				if err != nil && ctx.Err() != nil {
					stage = "expired"
				}
				if err != nil && stage == "saved" {
					stage = "storage"
				}
				job.step = device.Step{Stage: stage}
				job.running = false
				cancel()
				if err == nil {
					models.record(id, "saved")
				} else {
					models.attempts.Delete(id)
				}
			}()
			w.WriteHeader(http.StatusAccepted)
			json.NewEncoder(w).Encode(map[string]string{"session": job.token})
			return
		}
		if active == nil || active.id != id || !hmac.Equal([]byte(r.Header.Get("Authorization")), []byte("Bearer "+active.token)) {
			http.Error(w, "Forbidden", 403)
			return
		}
		switch r.Method {
		case http.MethodGet:
			json.NewEncoder(w).Encode(active.step)
		case http.MethodDelete:
			active.cancel()
			active.step = device.Step{Stage: "cancelled"}
			w.WriteHeader(204)
		default:
			w.Header().Set("Allow", "POST, GET, DELETE")
			http.Error(w, "Method not allowed", 405)
		}
	})
	return keys
}
