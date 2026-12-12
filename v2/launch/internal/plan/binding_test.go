package plan

import (
	"bytes"
	"testing"
)

func TestBindingRoundTrip(t *testing.T) {
	data := []byte("test-payload")
	namedID := "claude.0123456789abcdef12345678"

	// Named profile round-trip
	archive := BindProfile(namedID, data)
	got, err := UnbindProfile(namedID, archive)
	if err != nil {
		t.Fatal("named round-trip error:", err)
	}
	if !bytes.Equal(got, data) {
		t.Fatal("named round-trip mismatch")
	}

	// Legacy default provider keeps raw bytes
	legacy := BindProfile("claude", data)
	if !bytes.Equal(legacy, data) {
		t.Fatal("legacy bind altered data")
	}
	got, err = UnbindProfile("claude", data)
	if err != nil {
		t.Fatal("legacy unbind error:", err)
	}
	if !bytes.Equal(got, data) {
		t.Fatal("legacy unbind mismatch")
	}

	// Wrong account rejection
	sibling := "claude.0123456789abcdef87654321"
	if _, err := UnbindProfile(sibling, archive); err == nil {
		t.Fatal("wrong account accepted")
	}

	// Unbound archive rejected for named id
	if _, err := UnbindProfile(namedID, data); err == nil {
		t.Fatal("unbound archive accepted for named id")
	}
}
