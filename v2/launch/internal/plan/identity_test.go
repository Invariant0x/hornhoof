package plan

import (
	"strings"
	"testing"
)

func TestBaseProvider(t *testing.T) {
	if len(Providers) == 0 {
		t.Fatal("no providers loaded")
	}
	base := Providers[0]
	validSuffix := strings.Repeat("a", 24)
	validID := base.ID + "." + validSuffix

	tests := []struct {
		name string
		id   string
		want string
	}{
		{"bare valid", base.ID, base.ID},
		{"named valid", validID, base.ID},
		{"empty", "", ""},
		{"unknown bare", "nonexistent", ""},
		{"unknown named", "nonexistent." + validSuffix, ""},
		{"upper-case suffix", base.ID + "." + strings.Repeat("A", 24), ""},
		{"truncated suffix", base.ID + "." + strings.Repeat("a", 23), ""},
		{"nested suffix", base.ID + "." + validSuffix + "." + validSuffix, ""},
	}
	for _, tc := range tests {
		if got := ProviderID(tc.id); got != tc.want {
			t.Errorf("%s: ProviderID(%q) = %q, want %q", tc.name, tc.id, got, tc.want)
		}
	}
}
