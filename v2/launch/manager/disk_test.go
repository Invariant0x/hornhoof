package main

import "testing"

func TestProjectDiskSize(t *testing.T) {
	for _, tc := range []struct {
		choice string
		want   int
	}{{"", 20}, {"40", 40}, {"1", 1}, {"0", 0}, {"-20", 0}, {"20.5", 0}, {"99999999999999", 0}} {
		got, err := diskSize(tc.choice)
		if got != tc.want || (err != nil) != (tc.want == 0) {
			t.Errorf("%q: %d, %v", tc.choice, got, err)
		}
	}
}
