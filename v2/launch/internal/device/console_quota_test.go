package device

import "testing"

func TestAntigravityBucketAndClaudeWeek(t *testing.T) {
	agyRaw := []byte(`{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"buckets":[{"window":"7d","disabled":true,"reset_time":"2028-01-01T00:00:00Z"},{"window":"5h","disabled":true}]}]}}}`)
	snap := antigravityWindows(agyRaw)
	if len(snap.Windows) != 1 {
		t.Fatalf("expected 1 window, got %d", len(snap.Windows))
	}
	w, ok := snap.Windows["seven_day"]
	if !ok {
		t.Fatal("missing seven_day window")
	}
	if w.Used != 1.0 {
		t.Fatalf("expected Used 1.0, got %f", w.Used)
	}
	if w.ResetsAt != 1830297600 {
		t.Fatalf("expected ResetsAt 1830297600, got %d", w.ResetsAt)
	}

	claudeRaw := []byte(`{"five_hour":{"utilization":0,"resets_at":"2025-01-01T00:00:00Z"},"seven_day":{"utilization":100,"resets_at":"2025-01-07T00:00:00Z"}}`)
	snap2 := claudeWindows(claudeRaw)
	if len(snap2.Windows) != 2 {
		t.Fatalf("expected 2 windows, got %d", len(snap2.Windows))
	}
	fh, ok := snap2.Windows["five_hour"]
	if !ok {
		t.Fatal("missing five_hour window")
	}
	if fh.Used != 0.0 {
		t.Fatalf("expected five_hour Used 0.0, got %f", fh.Used)
	}
	sd, ok := snap2.Windows["seven_day"]
	if !ok {
		t.Fatal("missing seven_day window")
	}
	if sd.Used != 1.0 {
		t.Fatalf("expected seven_day Used 1.0, got %f", sd.Used)
	}
	if !snap2.Blocked {
		t.Fatal("expected Blocked true")
	}
}
