package device

import (
	"encoding/json"
	"testing"
)

func TestCodexReportedUsage(t *testing.T) {
	result := json.RawMessage(`{
		"rateLimits": {
			"primary": {
				"windowDurationMins": 10080,
				"usedPercent": 0,
				"resetsAt": 1800000000
			},
			"secondary": {
				"windowDurationMins": 300,
				"usedPercent": 75
			}
		}
	}`)

	report := codexWindows(result)

	weekly, ok := report.Windows["seven_day"]
	if !ok {
		t.Fatal("expected seven_day window")
	}
	if weekly.Used != 0 {
		t.Fatalf("expected used 0, got %v", weekly.Used)
	}
	if weekly.ResetsAt != 1800000000 {
		t.Fatalf("expected resetsAt 1800000000, got %v", weekly.ResetsAt)
	}

	five, ok := report.Windows["five_hour"]
	if !ok {
		t.Fatal("expected five_hour window")
	}
	if five.Used != 0.75 {
		t.Fatalf("expected used 0.75, got %v", five.Used)
	}

	// Blocked case: ordinaryUsageAllowed false, missing usedPercent.
	blockedResult := json.RawMessage(`{
		"ordinaryUsageAllowed": false,
		"rateLimits": {
			"primary": {
				"windowDurationMins": 300
			}
		}
	}`)

	blocked := codexWindows(blockedResult)
	if !blocked.Blocked {
		t.Fatal("expected Blocked true")
	}
	if len(blocked.Windows) != 0 {
		t.Fatalf("expected 0 windows, got %d", len(blocked.Windows))
	}
}
