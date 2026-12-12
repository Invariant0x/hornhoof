package main

import (
	"bufio"
	"slices"
	"strings"
	"testing"
)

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

func TestMenuAcceptsNewNameOrNumber(t *testing.T) {
	ps := []project{{name: "existing", percent: 50}, {name: "other", percent: 75}}
	for _, tc := range []struct {
		keys    string
		want    []string
		invalid bool
	}{
		{"north-studio\n", []string{"create", "north-studio"}, false},
		{"2\n1\n", []string{"open", "other"}, false},
		{"Q\n", nil, false}, {"1\nQ\n", nil, false}, {"99\n", nil, true}, {"-1\n", nil, true},
		{"9999999999999999999999999\n", nil, true},
	} {
		prev := input
		input = bufio.NewReader(strings.NewReader(tc.keys))
		got, err := menuCommand(ps)
		input = prev
		if (err != nil) != tc.invalid || !slices.Equal(got, tc.want) {
			t.Errorf("%q: %v, %v", tc.keys, got, err)
		}
	}
}

func TestCompanyNamesProduceUsableLocalKeys(t *testing.T) {
	for _, name := range []string{"North Studio", "Моя компания", "100% Studio $12", "home"} {
		k := localProjectKey(name)
		if !validName(k) || k != localProjectKey(name) {
			t.Fatal(name, k)
		}
	}
}

func TestMenuResourceProfiles(t *testing.T) {
	prev := input
	defer func() { input = prev }()
	c := capacity{cpus: 4, memory: 4 << 30}
	for _, tc := range []struct {
		keys string
		want int
	}{
		{"\n", 50}, {"1\n", 50}, {"2\n", 75}, {"3\n", 100},
		{"50%\n", 50}, {"75%\r\n", 75}, {" 100% \n", 100},
		{"50\n", 50}, {"75\n", 75}, {"100\n", 100},
		{"%\n", 0}, {"1%\n", 0}, {"2%\n", 0}, {"3%\n", 0},
		{"50%%\n", 0}, {"0\n", 0}, {"", 0}, {"100", 0},
	} {
		input = bufio.NewReader(strings.NewReader(tc.keys))
		got, err := chooseProfile(c, "")
		if got != tc.want || (err == nil) != (tc.want != 0) {
			t.Errorf("resource choice %q: got %d, %v, want %d", tc.keys, got, err, tc.want)
		}
	}
}
