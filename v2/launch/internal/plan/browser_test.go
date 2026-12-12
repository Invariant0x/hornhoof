package plan

import (
	"bytes"
	"crypto/rand"
	"testing"
)

func TestOnlyTheProjectMachineCanReadItsBrowserProfile(t *testing.T) {
	machine := make([]byte, 32)
	if _, err := rand.Read(machine); err != nil {
		t.Fatal(err)
	}
	key := ScopedKey(machine, "codex")
	public, err := PublicKey(key)
	if err != nil {
		t.Fatal(err)
	}
	clear := []byte("fictional provider profile")
	blob, err := SealBrowser(public, clear)
	if err != nil || bytes.Contains(blob, clear) {
		t.Fatal("profile was not sealed")
	}
	got, err := OpenBrowser(key, blob)
	if err != nil || !bytes.Equal(got, clear) {
		t.Fatal("machine could not restore profile")
	}
	for _, wrong := range [][]byte{public, ScopedKey(machine, "kimi"), ScopedKey([]byte("another machine"), "codex")} {
		if _, err := OpenBrowser(wrong, blob); err == nil {
			t.Fatal("opened profile with unrelated key")
		}
	}
	blob[len(blob)-1] ^= 1
	if _, err := OpenBrowser(key, blob); err == nil {
		t.Fatal("accepted changed ciphertext")
	}
}

func TestLimitTravelsWithTheSavedProfile(t *testing.T) {
	key := ScopedKey([]byte("fixture"), "claude")
	public, err := PublicKey(key)
	if err != nil {
		t.Fatal(err)
	}
	want := UsageLimit{Window: "seven_day", ResetsAt: 1797145200}
	b, err := SealLimited(public, []byte("profile"), want)
	if err != nil {
		t.Fatal(err)
	}
	got, err := ReadLimit(b)
	if err != nil || want != got {
		t.Fatal(got, err)
	}
	archive, err := OpenBrowser(key, b)
	if err != nil || string(archive) != "profile" {
		t.Fatal("could not restore limited profile")
	}
	b[9] ^= 1
	if _, err = OpenBrowser(key, b); err == nil {
		t.Fatal("changed reset time accepted")
	}
}

func TestSealLimitedRejectsUnknownWindow(t *testing.T) {
	public, err := PublicKey(ScopedKey([]byte("fixture"), "claude"))
	if err != nil {
		t.Fatal(err)
	}
	for _, window := range []string{"", "unknown", "seven_day ", "WEEKLY"} {
		if sealed, err := SealLimited(public, []byte("profile"), UsageLimit{Window: window}); err == nil || len(sealed) != 0 {
			t.Fatalf("unsupported usage window %q was silently saved", window)
		}
	}
	for _, window := range []string{"usage", "five_hour", "seven_day", "model"} {
		b, err := SealLimited(public, []byte("profile"), UsageLimit{Window: window})
		if err != nil {
			t.Fatal(err)
		}
		if got, err := ReadLimit(b); err != nil || got.Window != window {
			t.Fatalf("window %q did not round-trip", window)
		}
	}
}

func TestInspectProfileNeedsACompletePrefix(t *testing.T) {
	public, err := PublicKey(ScopedKey([]byte("fixture"), "claude"))
	if err != nil {
		t.Fatal(err)
	}
	data := []byte{1}
	ordinary, err := SealBrowser(public, data)
	if err != nil {
		t.Fatal(err)
	}
	pending, err := SealPending(public, data)
	if err != nil {
		t.Fatal(err)
	}
	want := UsageLimit{Window: "model"}
	limited, err := SealLimited(public, data, want)
	if err != nil {
		t.Fatal(err)
	}
	if ProfilePrefixSize != len(limited) {
		t.Fatal("wrong prefix bound")
	}
	for _, b := range [][]byte{append([]byte{EnvelopeVersion}, make([]byte, EnvelopeSize)...), ordinary, pending, limited} {
		if _, ok := InspectProfile(b[:len(b)-1]); ok {
			t.Fatalf("accepted truncated version %d", b[0])
		}
		if l, ok := InspectProfile(b); !ok || (b[0] == LimitedEnvelope) != (l == want) {
			t.Fatalf("invalid metadata for version %d", b[0])
		}
	}
	limited[1] = 255
	for _, b := range [][]byte{nil, {255}, limited} {
		if _, ok := InspectProfile(b); ok {
			t.Fatal("accepted malformed profile")
		}
	}
}
