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
