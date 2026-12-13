package main

import (
	"math"
	"net/http"
	"time"

	_ "time/tzdata"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
)

type usagePeriod struct {
	Total      int64 `json:"total"`
	Input      int64 `json:"input"`
	Output     int64 `json:"output"`
	Reasoning  int64 `json:"reasoning"`
	CacheRead  int64 `json:"cacheRead"`
	CacheWrite int64 `json:"cacheWrite"`
	Turns      int64 `json:"turns"`
	NoData     int64 `json:"noData"`
}

func safeAdd(dst *int64, v int64) bool {
	if v < 0 || v > math.MaxInt64-*dst {
		return false
	}
	*dst += v
	return true
}

func (p *usagePeriod) add(v opencode.TokenUsage) bool {
	p.Turns++
	if !v.Known {
		p.NoData++
		return true
	}
	if !safeAdd(&p.Total, v.Total) {
		return false
	}
	if !safeAdd(&p.Input, v.Input) {
		return false
	}
	if !safeAdd(&p.Output, v.Output) {
		return false
	}
	if !safeAdd(&p.Reasoning, v.Reasoning) {
		return false
	}
	if !safeAdd(&p.CacheRead, v.CacheRead) {
		return false
	}
	if !safeAdd(&p.CacheWrite, v.CacheWrite) {
		return false
	}
	return true
}

func (t *companyService) usageDetail(w http.ResponseWriter, r *http.Request, id string) {
	now := time.Now().UTC()
	untilMs := now.UnixMilli()
	sinceMs := now.Add(-usageWindow).UnixMilli()

	tz := time.UTC
	if tzStr := r.Header.Get("X-Hornhoof-Time-Zone"); tzStr != "" {
		if loc, err := time.LoadLocation(tzStr); err == nil {
			tz = loc
		}
	}
	localNow := now.In(tz)
	todayMs := time.Date(localNow.Year(), localNow.Month(), localNow.Day(), 0, 0, 0, 0, tz).UnixMilli()
	weekMs := now.Add(-168 * time.Hour).UnixMilli()

	files, err := t.disk.ListFiles("session-")
	if err != nil {
		result(w, 500, nil)
		return
	}

	days := map[string]int64{}
	models := map[string]int64{}
	var all, today, week, month usagePeriod
	overflow := false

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
		_, err = opencode.VisitTokenUsage(data, 1, untilMs, func(v opencode.TokenUsage) {
			if overflow {
				return
			}
			if !all.add(v) {
				overflow = true
				return
			}
			if v.At >= todayMs {
				if !today.add(v) {
					overflow = true
					return
				}
			}
			if v.At > weekMs {
				if !week.add(v) {
					overflow = true
					return
				}
			}
			if v.At >= sinceMs {
				if !month.add(v) {
					overflow = true
					return
				}
				if v.Known {
					day := time.UnixMilli(v.At).UTC().Format("2006-01-02")
					days[day] += v.Total
					models[v.Model] += v.Total
				}
			}
		})
		if err != nil {
			result(w, 500, nil)
			return
		}
	}
	if overflow {
		result(w, 500, nil)
		return
	}
	if all.Turns == 0 {
		result(w, 204, nil)
		return
	}
	result(w, 200, map[string]any{
		"total":  month.Total,
		"days":   days,
		"models": models,
		"periods": map[string]usagePeriod{
			"today": today,
			"week":  week,
			"month": month,
			"all":   all,
		},
	})
}
