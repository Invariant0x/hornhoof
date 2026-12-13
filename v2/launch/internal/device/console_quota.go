package device

import (
	"encoding/json"
	"strings"
	"time"
)

type agyResponse struct {
	Status  string      `json:"status"`
	Command *agyCommand `json:"command"`
}

type agyCommand struct {
	Name string   `json:"name"`
	Data *agyData `json:"data"`
}

type agyData struct {
	Groups []agyGroup `json:"groups"`
}

type agyGroup struct {
	Name    string      `json:"name"`
	Buckets []agyBucket `json:"buckets"`
}

type agyBucket struct {
	Window            string   `json:"window"`
	RemainingFraction *float64 `json:"remaining_fraction"`
	ResetTime         string   `json:"reset_time"`
	Disabled          bool     `json:"disabled"`
}

type claudeWindow struct {
	Utilization *float64 `json:"utilization"`
	ResetsAt    string   `json:"resets_at"`
}

func parseReset(s string) int64 {
	if s == "" {
		return 0
	}
	t, err := time.Parse(time.RFC3339, s)
	if err != nil {
		return 0
	}
	return t.Unix()
}

func agyBucketWindow(bucket agyBucket) (Window, bool) {
	name := agyWindowName(bucket.Window)
	if name == "" {
		return Window{}, false
	}
	resetsAt := parseReset(bucket.ResetTime)
	if bucket.Disabled {
		if resetsAt == 0 {
			return Window{}, false
		}
		return Window{Used: 1.0, ResetsAt: resetsAt}, true
	}
	if bucket.RemainingFraction == nil {
		return Window{}, false
	}
	used := max(0.0, min(1.0, 1.0-*bucket.RemainingFraction))
	w := Window{Used: used}
	if resetsAt > 0 {
		w.ResetsAt = resetsAt
	}
	return w, true
}

func agyMergeWindow(dst map[string]Window, name string, w Window) {
	if e, ok := dst[name]; !ok || w.Used > e.Used || (w.Used == e.Used && w.ResetsAt > e.ResetsAt) {
		dst[name] = w
	}
}

func agyGroupName(name string) string {
	n := strings.TrimSpace(name)
	r := []rune(n)
	if len(r) > 64 {
		n = string(r[:64])
	}
	return n
}

func antigravityWindows(raw []byte) RateSnapshot {
	var snap RateSnapshot

	var resp agyResponse
	if err := json.Unmarshal(raw, &resp); err != nil {
		return snap
	}

	if resp.Status != "SUCCESS" || resp.Command == nil || resp.Command.Name != "usage" || resp.Command.Data == nil {
		return snap
	}

	best := make(map[string]Window)
	allNamed := len(resp.Command.Data.Groups) > 0
	var groupWindows []RateGroup
	hasWindows := false
	allBlocked := true

	for _, group := range resp.Command.Data.Groups {
		gName := agyGroupName(group.Name)
		if gName == "" {
			allNamed = false
		}
		gBest := make(map[string]Window)
		groupHasWindows := false
		groupBlocked := false
		for _, bucket := range group.Buckets {
			w, ok := agyBucketWindow(bucket)
			if !ok {
				continue
			}
			groupHasWindows = true
			if w.Used >= 1.0 {
				groupBlocked = true
			}
			name := agyWindowName(bucket.Window)
			agyMergeWindow(gBest, name, w)
			agyMergeWindow(best, name, w)
		}
		if groupHasWindows {
			hasWindows = true
			if !groupBlocked {
				allBlocked = false
			}
		}
		if allNamed && len(gBest) > 0 {
			groupWindows = append(groupWindows, RateGroup{Name: gName, Windows: gBest, Blocked: groupBlocked})
		}
	}

	if len(best) > 0 {
		snap.Windows = best
	}

	if hasWindows && allBlocked {
		snap.Blocked = true
	}

	if allNamed && len(groupWindows) > 1 && len(groupWindows) <= 8 {
		snap.Groups = groupWindows
	}

	return snap
}

func agyWindowName(key string) string {
	switch key {
	case "5h", "five_hour":
		return "five_hour"
	case "1d", "24h", "daily":
		return "one_day"
	case "7d", "weekly", "seven_day":
		return "seven_day"
	case "month", "monthly":
		return "month"
	default:
		return ""
	}
}

func claudeWindows(raw []byte) RateSnapshot {
	var snap RateSnapshot

	var data map[string]json.RawMessage
	if err := json.Unmarshal(raw, &data); err != nil {
		return snap
	}

	knownKeys := map[string]bool{
		"five_hour":        true,
		"seven_day":        true,
		"seven_day_opus":   true,
		"seven_day_sonnet": true,
	}

	windows := make(map[string]Window)

	for key, rawVal := range data {
		if !knownKeys[key] {
			continue
		}

		var w claudeWindow
		if err := json.Unmarshal(rawVal, &w); err != nil {
			continue
		}

		if w.Utilization == nil {
			continue
		}

		used := max(0.0, min(1.0, *w.Utilization/100.0))

		win := Window{Used: used}
		if r := parseReset(w.ResetsAt); r > 0 {
			win.ResetsAt = r
		}

		windows[key] = win

		if used >= 1.0 {
			snap.Blocked = true
		}
	}

	if len(windows) > 0 {
		snap.Windows = windows
	}

	return snap
}
