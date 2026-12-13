package device

import (
	"math"
	"testing"
	"time"
)

func TestOfferedChoice(t *testing.T) {
	opts := []ModelOption{
		{ID: "gemini-4-neon", Name: "Neon", Efforts: []string{"low", "high"}},
		{ID: "default", Name: "Sample"},
	}
	tests := []struct {
		id, level string
		ok        bool
	}{
		{"gemini-4-neon", "", true},
		{"gemini-4-neon", "high", true},
		{"gemini-4-neon", "ultra", false},
		{"default", "low", false},
		{"default", "", true},
		{"not-an-option", "", false},
		{"GEMINI-4-NEON", "low", false},
	}
	for _, tc := range tests {
		if got := OfferedChoice(opts, tc.id, tc.level); got != tc.ok {
			t.Errorf("OfferedChoice(%q,%q)=%v want %v", tc.id, tc.level, got, tc.ok)
		}
	}
}

func TestGroupSelection(t *testing.T) {
	snap := RateSnapshot{
		Windows: map[string]Window{"seven_day": {Used: .12}},
		Groups: []RateGroup{
			{Name: "Gemini Models", Windows: map[string]Window{"seven_day": {Used: .12}}},
			{Name: "Claude and GPT models", Blocked: true, Windows: map[string]Window{"seven_day": {Used: 1}}},
		},
	}
	tests := []struct {
		id   string
		want bool
	}{
		{"gemini-4-neon", true},
		{"GPT-6", false},
		{"claude-44", false},
		{"Unknown", false},
		{"", false},
		{"Gemini GPT", false},
		{"Gemini 4 Models", true},
		{"notgemini", false},
	}
	for _, tc := range tests {
		if got := snap.HasAllowance(tc.id); got != tc.want {
			t.Errorf("HasAllowance(%q)=%v want %v", tc.id, got, tc.want)
		}
	}
}

func TestGlobalBlockAndNoWindows(t *testing.T) {
	free := map[string]Window{"seven_day": {Used: .12}}
	if (RateSnapshot{}).HasAllowance("gpt") {
		t.Error("empty snapshot should have no allowance")
	}
	if (RateSnapshot{Windows: free, Blocked: true}).HasAllowance("gpt") {
		t.Error("global block should deny all")
	}
	if !(RateSnapshot{Windows: free}).HasAllowance("gpt") {
		t.Error("ungrouped active window should allow")
	}
}

func TestRateSnapshotRejectsBadUsage(t *testing.T) {
	free := Window{Used: 0}
	bad := []struct {
		name string
		val  float64
	}{
		{"NaN", math.NaN()},
		{"+Inf", math.Inf(1)},
		{"negative", -0.01},
		{"full_with_free_window", 1.0},
	}
	for _, tc := range bad {
		t.Run(tc.name, func(t *testing.T) {
			snap := RateSnapshot{
				Windows: map[string]Window{
					"seven_day": {Used: tc.val},
					"other":     free,
				},
			}
			if snap.HasAllowance("gpt") {
				t.Errorf("expected rejection for %s usage even with one free window", tc.name)
			}
		})
	}
}

func TestRateSnapshotFreshZeroAccepted(t *testing.T) {
	snap := RateSnapshot{
		Windows: map[string]Window{
			"seven_day": {Used: 0},
		},
	}
	if !snap.HasAllowance("gpt") {
		t.Error("fresh zero usage should be accepted")
	}
}

func TestAllowanceAtReset(t *testing.T) {
	now := time.Unix(1800000000, 0)
	snap := RateSnapshot{
		Windows: map[string]Window{
			"seven_day": {Used: 0.5, ResetsAt: now.Unix()},
		},
	}
	if !snap.HasAllowanceAt("sample", now.Add(-time.Second)) {
		t.Error("expected allowance before reset")
	}
	if snap.HasAllowanceAt("sample", now) {
		t.Error("expected no allowance at reset")
	}
	if snap.HasAllowanceAt("sample", now.Add(time.Second)) {
		t.Error("expected no allowance after reset")
	}
}
