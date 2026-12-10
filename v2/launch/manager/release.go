package main

import (
	"fmt"
	"os"
	"regexp"
	"strings"
)

// The verified installer supplies the two archive hashes. Keep a pair beside the manager for offline use.
const pinsEnv = "HORNHOOF_IMAGE_PINS"

var pinsFormat = regexp.MustCompile(`^[0-9a-f]{64} [0-9a-f]{64}$`)

func pinsFile() (string, error) {
	exe, err := os.Executable()
	return exe + ".images", err
}
func cacheRelease() error {
	pins := os.Getenv(pinsEnv)
	if pins == "" {
		return nil
	}
	if !pinsFormat.MatchString(pins) {
		return fmt.Errorf("invalid Hornhoof release hashes")
	}
	file, err := pinsFile()
	if err != nil {
		return err
	}
	previous, err := os.ReadFile(file)
	if err == nil && string(previous) == pins {
		return nil
	}
	if err != nil && !os.IsNotExist(err) {
		return err
	}
	return writeFile(file, []byte(pins))
}
func releaseDigest(arch string) (string, error) {
	pins := os.Getenv(pinsEnv)
	if pins == "" {
		file, err := pinsFile()
		if err != nil {
			return "", err
		}
		raw, err := os.ReadFile(file)
		if err != nil {
			return "", fmt.Errorf("run the Hornhoof installer to load this release: %w", err)
		}
		pins = string(raw)
	}
	if !pinsFormat.MatchString(pins) {
		return "", fmt.Errorf("invalid Hornhoof release hashes")
	}
	arm, amd, _ := strings.Cut(pins, " ")
	switch arch {
	case "amd64":
		return amd, nil
	case "arm64":
		return arm, nil
	}
	return "", fmt.Errorf("unsupported image architecture %s", arch)
}
