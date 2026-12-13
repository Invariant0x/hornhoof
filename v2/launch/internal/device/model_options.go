package device

import (
	"encoding/json"
	"regexp"
	"strings"
	"unicode/utf8"
)

// ModelOption describes a model and its available effort levels.
type ModelOption struct {
	ID            string   `json:"id"`
	Name          string   `json:"name"`
	Efforts       []string `json:"efforts,omitempty"`
	DefaultEffort string   `json:"defaultEffort,omitempty"`
}

var effortOrder = []string{"none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"}

var pinnedEffortOrder = []string{"none", "low", "medium", "high", "xhigh", "max"}

var agyLevelRe = regexp.MustCompile(`^(.*\S) \((\w+)\)$`)

var agyRowRe = regexp.MustCompile(`^(\S+)(?:\t+| {2,})(\S.*?)\s*$`)

func sanitizeEffort(e string) string {
	e = strings.ToLower(strings.TrimSpace(e))
	for _, v := range effortOrder {
		if e == v {
			return e
		}
	}
	return ""
}

func dedupEfforts(levels []string) []string {
	seen := make(map[string]bool)
	var out []string
	for _, v := range effortOrder {
		for _, l := range levels {
			if l == v && !seen[l] {
				seen[l] = true
				out = append(out, l)
			}
		}
	}
	return out
}

func validName(s string) bool {
	if s == "" || len(s) > 80 || !utf8.ValidString(s) {
		return false
	}
	if strings.TrimSpace(s) == "" {
		return false
	}
	for _, r := range s {
		if r < 0x20 || r == 0x7f {
			return false
		}
	}
	return true
}

func validID(s string) bool {
	return validName(s)
}

type normalizedRow struct {
	id      string
	name    string
	efforts []string
	def     string
}

func appendNormalized(out []ModelOption, seen map[string]bool, r normalizedRow) []ModelOption {
	if r.id == "" || seen[r.id] {
		return out
	}
	seen[r.id] = true
	opt := ModelOption{ID: r.id, Name: r.name}
	if deduped := dedupEfforts(r.efforts); len(deduped) > 0 {
		opt.Efforts = deduped
	}
	if r.def != "" {
		for _, e := range opt.Efforts {
			if e == r.def {
				opt.DefaultEffort = r.def
				break
			}
		}
	}
	out = append(out, opt)
	return out
}

type codexModel struct {
	Slug                     string `json:"slug"`
	DisplayName              string `json:"display_name"`
	Visibility               string `json:"visibility"`
	SupportedReasoningLevels []struct {
		Effort string `json:"effort"`
	} `json:"supported_reasoning_levels"`
	DefaultReasoningLevel string `json:"default_reasoning_level"`
}

type codexEnvelope struct {
	Models []codexModel `json:"models"`
}

func codexOptions(raw []byte) []ModelOption {
	var env codexEnvelope
	if err := json.Unmarshal(raw, &env); err != nil {
		return nil
	}
	var out []ModelOption
	seen := make(map[string]bool)
	for _, m := range env.Models {
		if m.Visibility != "list" || !validID(m.Slug) || !validName(m.DisplayName) {
			continue
		}
		var levels []string
		for _, l := range m.SupportedReasoningLevels {
			if e := sanitizeEffort(l.Effort); e != "" {
				levels = append(levels, e)
			}
		}
		out = appendNormalized(out, seen, normalizedRow{
			id:      m.Slug,
			name:    m.DisplayName,
			efforts: levels,
			def:     sanitizeEffort(m.DefaultReasoningLevel),
		})
		if len(out) >= 60 {
			break
		}
	}
	return out
}

type agyRow struct {
	id   string
	name string
}

type agyGroupInfo struct {
	id     string
	levels []string
}

func agyParseLevel(name string) (model string, level string, ok bool) {
	m := agyLevelRe.FindStringSubmatch(name)
	if m == nil {
		return "", "", false
	}
	lv := strings.ToLower(strings.TrimSpace(m[2]))
	for _, v := range pinnedEffortOrder {
		if lv == v {
			return m[1], lv, true
		}
	}
	return "", "", false
}

func agyBuildGroups(rows []agyRow) map[string]agyGroupInfo {
	groups := make(map[string]agyGroupInfo)
	for _, r := range rows {
		model, level, ok := agyParseLevel(r.name)
		if !ok {
			continue
		}
		var id string
		suffix := "-" + level
		if strings.HasSuffix(r.id, suffix) {
			id = r.id[:len(r.id)-len(suffix)]
		}
		prev, exists := groups[model]
		if !exists {
			groups[model] = agyGroupInfo{id: id, levels: []string{level}}
			continue
		}
		if prev.id != id {
			prev.id = ""
		}
		prev.levels = append(prev.levels, level)
		groups[model] = prev
	}
	return groups
}

func antigravityOptions(listing string) []ModelOption {
	var rows []agyRow
	seenRow := make(map[string]bool)
	for _, line := range strings.Split(listing, "\n") {
		m := agyRowRe.FindStringSubmatch(line)
		if m == nil {
			continue
		}
		if !validID(m[1]) || !validName(m[2]) {
			continue
		}
		key := m[1] + "\t" + m[2]
		if seenRow[key] {
			continue
		}
		seenRow[key] = true
		rows = append(rows, agyRow{
			id:   m[1],
			name: m[2],
		})
	}
	groups := agyBuildGroups(rows)
	var out []ModelOption
	seen := make(map[string]bool)
	for _, r := range rows {
		model, _, ok := agyParseLevel(r.name)
		g := groups[model]
		if !ok || g.id == "" || len(g.levels) < 2 {
			out = appendNormalized(out, seen, normalizedRow{id: r.id, name: r.name})
			if len(out) >= 60 {
				break
			}
			continue
		}
		out = appendNormalized(out, seen, normalizedRow{
			id:      g.id,
			name:    model,
			efforts: g.levels,
		})
		if len(out) >= 60 {
			break
		}
	}
	return out
}
