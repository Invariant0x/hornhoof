package device

import (
	"encoding/json"
	"strconv"
)

type Window struct {
	Used     float64 `json:"used"`
	ResetsAt int64   `json:"resetsAt,omitempty"`
}

type RateGroup struct {
	Name    string            `json:"name"`
	Windows map[string]Window `json:"windows"`
	Blocked bool              `json:"blocked,omitempty"`
}

type RateSnapshot struct {
	Windows   map[string]Window `json:"windows,omitempty"`
	Blocked   bool              `json:"blocked,omitempty"`
	Groups    []RateGroup       `json:"groups,omitempty"`
	CheckedAt int64             `json:"checkedAt,omitempty"`
}

type codexRateLimits struct {
	OrdinaryUsageAllowed *bool `json:"ordinaryUsageAllowed"`
	RateLimits           struct {
		Primary   json.RawMessage `json:"primary"`
		Secondary json.RawMessage `json:"secondary"`
		Reached   string          `json:"rateLimitReachedType"`
	} `json:"rateLimits"`
}

func codexWindows(result json.RawMessage) RateSnapshot {
	var snap RateSnapshot

	var top codexRateLimits
	if err := json.Unmarshal(result, &top); err != nil {
		return snap
	}

	if top.OrdinaryUsageAllowed != nil && !*top.OrdinaryUsageAllowed {
		snap.Blocked = true
	}
	if top.RateLimits.Reached != "" {
		snap.Blocked = true
	}

	for _, raw := range []json.RawMessage{top.RateLimits.Primary, top.RateLimits.Secondary} {
		if raw == nil {
			continue
		}
		var w struct {
			UsedPercent        *float64 `json:"usedPercent"`
			WindowDurationMins *int64   `json:"windowDurationMins"`
			ResetsAt           *int64   `json:"resetsAt"`
		}
		if err := json.Unmarshal(raw, &w); err != nil {
			continue
		}
		if w.UsedPercent == nil || w.WindowDurationMins == nil {
			continue
		}
		mins := *w.WindowDurationMins
		if mins <= 0 {
			continue
		}
		name := windowName(mins)
		used := max(0.0, min(1.0, *w.UsedPercent/100))
		win := Window{Used: used}
		if w.ResetsAt != nil {
			win.ResetsAt = *w.ResetsAt
		}
		if snap.Windows == nil {
			snap.Windows = make(map[string]Window)
		}
		snap.Windows[name] = win
	}

	return snap
}

func windowName(mins int64) string {
	switch mins {
	case 300:
		return "five_hour"
	case 1440:
		return "one_day"
	case 10080:
		return "seven_day"
	default:
		return strconv.FormatInt(mins, 10) + "_minutes"
	}
}
