package device

import (
	"strings"
	"time"
	"unicode"
)

// OfferedChoice returns true when the given model ID and effort level
// exactly match an option in the provided slice.
func OfferedChoice(options []ModelOption, id, effort string) bool {
	if id == "" {
		return false
	}
	for _, opt := range options {
		if opt.ID != id {
			continue
		}
		if effort == "" {
			return true
		}
		for _, e := range opt.Efforts {
			if e == effort {
				return true
			}
		}
		return false
	}
	return false
}

// wordsOf extracts meaningful words from text: lowercase, split on
// non-letter/non-digit boundaries, keeping only tokens longer than one
// character that contain at least one letter.
func wordsOf(text string) map[string]bool {
	result := make(map[string]bool)
	for _, w := range strings.FieldsFunc(text, func(r rune) bool {
		return !unicode.IsLetter(r) && !unicode.IsNumber(r)
	}) {
		if len([]rune(w)) > 1 && strings.ContainsFunc(w, unicode.IsLetter) {
			result[strings.ToLower(w)] = true
		}
	}
	return result
}

// modelGroup finds the uniquely matched group for a model by reference
// matching. Returns the index into groups, or -1 if no unique match.
func modelGroup(groups []RateGroup, model string) int {
	if len(groups) == 0 || model == "" {
		return -1
	}
	modelWords := wordsOf(model)
	groupWords := make([]map[string]bool, len(groups))
	counts := make(map[string]int)
	for i, g := range groups {
		groupWords[i] = wordsOf(g.Name)
		for w := range groupWords[i] {
			counts[w]++
		}
	}
	scores := make([]int, len(groups))
	for i := range groups {
		for w := range groupWords[i] {
			if modelWords[w] && counts[w] == 1 {
				scores[i]++
			}
		}
	}
	best, idx := 0, -1
	for i, s := range scores {
		if s > best {
			best, idx = s, i
		}
	}
	if best == 0 {
		return -1
	}
	for i, s := range scores {
		if s == best && i != idx {
			return -1
		}
	}
	return idx
}

// HasAllowance reports whether the snapshot indicates available quota
// for the given model.
func (s RateSnapshot) HasAllowance(model string) bool {
	return s.HasAllowanceAt(model, time.Now())
}

// HasAllowanceAt reports whether the snapshot indicates available quota
// for the given model at the specified time.
func (s RateSnapshot) HasAllowanceAt(model string, now time.Time) bool {
	_, ok := s.AllowanceAt(model, now)
	return ok
}

// AllowanceAt returns the earliest positive reset time and whether quota
// is available for the given model at the specified time. On any denial
// it returns the zero time and false.
func (s RateSnapshot) AllowanceAt(model string, now time.Time) (time.Time, bool) {
	if s.Blocked || model == "" {
		return time.Time{}, false
	}
	windows := s.Windows
	if len(s.Groups) > 0 {
		idx := modelGroup(s.Groups, model)
		if idx < 0 {
			return time.Time{}, false
		}
		g := s.Groups[idx]
		if g.Blocked || len(g.Windows) == 0 {
			return time.Time{}, false
		}
		windows = g.Windows
	}
	if len(windows) == 0 {
		return time.Time{}, false
	}
	var earliest time.Time
	for _, w := range windows {
		if !(w.Used >= 0 && w.Used < 1) {
			return time.Time{}, false
		}
		if w.ResetsAt != 0 {
			if w.ResetsAt <= now.Unix() {
				return time.Time{}, false
			}
			t := time.Unix(w.ResetsAt, 0)
			if earliest.IsZero() || t.Before(earliest) {
				earliest = t
			}
		}
	}
	return earliest, true
}
