package main

import (
	"strings"
	"testing"
)

func TestExactDeleteConfirmation(t *testing.T) {
	for _, tc := range []struct {
		input string
		yes   bool
	}{{"", false}, {"\n", false}, {"yes\n", false}, {"studio", false}, {"Studio\n", false}, {"studio2\n", false}, {"studio\n", true}, {"studio\r\n", true}} {
		if got := confirmedName(strings.NewReader(tc.input), "studio"); got != tc.yes {
			t.Errorf("input %q gave %v", tc.input, got)
		}
	}
}
