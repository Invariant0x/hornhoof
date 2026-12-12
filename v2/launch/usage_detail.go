package main

import (
	"math"
	"net/http"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
)

func (t *companyService) usageDetail(w http.ResponseWriter, r *http.Request, id string) {
	now := time.Now().UTC()
	untilMs := now.UnixMilli()
	sinceMs := now.Add(-usageWindow).UnixMilli()
	files, err := t.disk.ListFiles("session-")
	if err != nil {
		result(w, 500, nil)
		return
	}
	var total int64
	hasReading := false
	overflow := false
	days := map[string]int64{}
	models := map[string]int64{}
	for _, f := range files {
		if usageArchiveID(f) != id {
			continue
		}
		if r.Context().Err() != nil {
			result(w, 500, nil)
			return
		}
		data, err := t.disk.ReadFile(f)
		if err != nil {
			result(w, 500, nil)
			return
		}
		_, err = opencode.VisitUsageWithin(data, sinceMs, untilMs, func(at int64, model string, tokens int64) {
			if tokens > math.MaxInt64-total {
				overflow = true
				return
			}
			hasReading = true
			day := time.UnixMilli(at).UTC().Format("2006-01-02")
			days[day] += tokens
			models[model] += tokens
			total += tokens
		})
		if err != nil || overflow {
			result(w, 500, nil)
			return
		}
	}
	if !hasReading {
		result(w, 204, nil)
		return
	}
	result(w, 200, map[string]any{
		"total":  total,
		"days":   days,
		"models": models,
	})
}
