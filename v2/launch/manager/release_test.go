package main

import (
	"strings"
	"testing"
)

func TestImagePinsFollowTheDockerEngineArchitecture(t *testing.T) {
	arm, amd := strings.Repeat("a", 64), strings.Repeat("b", 64)
	t.Setenv(pinsEnv, arm+" "+amd)
	for arch, want := range map[string]string{"arm64": arm, "amd64": amd} {
		got, err := releaseDigest(arch)
		if err != nil || got != want {
			t.Fatal(arch, got, err)
		}
	}
	t.Setenv(pinsEnv, "not a release")
	if _, err := releaseDigest("amd64"); err == nil {
		t.Fatal("accepted malformed release metadata")
	}
}
