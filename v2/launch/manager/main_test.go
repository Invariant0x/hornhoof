package main

import "testing"

func TestDockerCapacityProfiles(t *testing.T) {
	for _, c := range []struct {
		percent int
		cpu     string
		mem     int64
	}{{50, "1.500", 1536}, {75, "2.250", 2304}, {100, "3.000", 3072}} {
		limits, err := makeLimits(3, 3221225472, c.percent)
		if err != nil || limits.cpu != c.cpu || limits.mib != c.mem {
			t.Errorf("%d: %+v, %v", c.percent, limits, err)
		}
	}
	if _, err := makeLimits(3, 3221225472, 0); err == nil {
		t.Fatal("invalid percentage accepted")
	}
}
func TestProjectNames(t *testing.T) {
	for _, n := range []string{"home", "design-2"} {
		if !validName(n) {
			t.Fatal(n)
		}
	}
	for _, n := range []string{"", "A B", "../other", "--other"} {
		if validName(n) {
			t.Fatal(n)
		}
	}
}
