package plan

import (
	"crypto/ecdh"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	"golang.org/x/crypto/nacl/box"
)

const BrowserEnvelope byte = 2

func ScopedKey(machine []byte, id string) []byte {
	key, _ := hex.DecodeString(Grant(string(machine), "profile/"+id))
	return key
}
func PublicKey(key []byte) ([]byte, error) {
	private, err := ecdh.X25519().NewPrivateKey(key)
	if err != nil {
		return nil, err
	}
	return private.PublicKey().Bytes(), nil
}

// The project can save a new login with its public key. Only the machine can restore it.
func SealBrowser(public, data []byte) ([]byte, error) {
	if len(public) != 32 || int64(len(data)+1+box.AnonymousOverhead) > MaxProfile {
		return nil, fmt.Errorf("invalid browser profile")
	}
	return box.SealAnonymous([]byte{BrowserEnvelope}, data, (*[32]byte)(public), rand.Reader)
}
func OpenBrowser(key, data []byte) ([]byte, error) {
	public, err := PublicKey(key)
	if err != nil || len(data) < 1 || data[0] != BrowserEnvelope {
		return nil, fmt.Errorf("invalid browser envelope")
	}
	out, ok := box.OpenAnonymous(nil, data[1:], (*[32]byte)(public), (*[32]byte)(key))
	if !ok {
		return nil, fmt.Errorf("could not unlock browser profile")
	}
	return out, nil
}
