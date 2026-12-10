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
