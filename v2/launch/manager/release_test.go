package main

import (
	"crypto/sha256"
	"debug/elf"
	"debug/macho"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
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

func TestPublishedShellSelectsANativeManager(t *testing.T) {
	dir := os.Getenv("HORNHOOF_TEST_RELEASE_DIR")
	if dir == "" {
		t.Skip("set HORNHOOF_TEST_RELEASE_DIR to test the release bootstrap")
	}
	raw, err := os.ReadFile(filepath.Join(dir, "install.sh"))
	if err != nil {
		t.Fatal(err)
	}
	detect := regexp.MustCompile(`(?ms)^detect_system\(\) \{.*?^\}`).Find(raw)
	selection := regexp.MustCompile(`(?ms)^  case "\$OS-.*?^  esac`).Find(raw)
	if len(detect) == 0 || len(selection) == 0 {
		t.Fatal("release lacks the platform selector")
	}
	for _, tc := range []struct{ system, machine, format string }{
		{"Darwin", "x86_64", "x86_64"}, {"Darwin", "arm64", "arm64"}, {"Linux", "x86_64", "x86-64"}, {"Linux", "aarch64", "aarch64"},
	} {
		sh := `uname(){ if [ "$1" = "-s" ]; then echo "$QA_SYSTEM"; else echo "$QA_ARCH"; fi; }; fail(){ exit 1; };` + "\n" + string(detect) + "\ndetect_system\n" + string(selection) + "\nprintf '%s' \"$digest\""
		cmd := exec.Command("bash", "-c", sh)
		cmd.Env = append(os.Environ(), "QA_SYSTEM="+tc.system, "QA_ARCH="+tc.machine)
		output, err := cmd.Output()
		if err != nil {
			t.Fatal(tc, err)
		}
		path := filepath.Join(dir, "files", string(output)+".bin")
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		hash := fmt.Sprintf("%x", sha256.Sum256(data))
		if hash != string(output) {
			t.Fatal(tc, "digest mismatch")
		}
		var format string
		if tc.system == "Darwin" {
			f, e := macho.Open(path)
			if e != nil {
				t.Fatal(e)
			}
			switch f.Cpu {
			case macho.CpuAmd64:
				format = "x86_64"
			case macho.CpuArm64:
				format = "arm64"
			}
			f.Close()
		} else {
			f, e := elf.Open(path)
			if e != nil {
				t.Fatal(e)
			}
			switch f.Machine {
			case elf.EM_X86_64:
				format = "x86-64"
			case elf.EM_AARCH64:
				format = "aarch64"
			}
			f.Close()
		}
		if format != tc.format {
			t.Fatalf("%v got %s", tc, format)
		}
	}
}
