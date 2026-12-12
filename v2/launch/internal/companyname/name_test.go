package companyname

import (
	"strings"
	"testing"
)

func TestCompanyNameEncoding(t *testing.T) {
	for _, name := range []string{"Café", strings.Repeat("🌍", 80), "Studio 100%"} {
		if !Valid(name) {
			t.Errorf("rejected valid name %q", name)
		}
	}
	for _, name := range []string{"", "  ", "a\nb", strings.Repeat("🌍", 81), "Studio\xff", "End\xe2\x82"} {
		if Valid(name) {
			t.Errorf("accepted invalid name %q", name)
		}
	}
}
