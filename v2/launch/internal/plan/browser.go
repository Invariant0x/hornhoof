package plan

import (
	"bytes"
	"crypto/ecdh"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	"golang.org/x/crypto/nacl/box"
)

const BrowserEnvelope byte = 2
const PendingEnvelope byte = 3

// The largest minimum prefix covers a limited profile with a nonempty payload.
const ProfilePrefixSize = HeaderSize + box.AnonymousOverhead + len(limitTag) + HeaderSize + 1

// InspectProfile checks the envelope shape. Only the machine can authenticate the ciphertext.
func InspectProfile(b []byte) (UsageLimit, bool) {
	if len(b) > 0 {
		switch b[0] {
		case EnvelopeVersion:
			return UsageLimit{}, len(b) > EnvelopeSize
		case BrowserEnvelope:
			return UsageLimit{}, len(b) > 1+box.AnonymousOverhead
		case PendingEnvelope:
			return UsageLimit{}, len(b) > 1+box.AnonymousOverhead+len(pendingTag)
		case LimitedEnvelope:
			limit, err := ReadLimit(b)
			return limit, err == nil && len(b) >= ProfilePrefixSize
		}
	}
	return UsageLimit{}, false
}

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

const pendingTag = "Hornhoof pending model verification\x00"

func SealPending(public, data []byte) ([]byte, error) {
	blob, err := SealBrowser(public, append([]byte(pendingTag), data...))
	if err == nil {
		blob[0] = PendingEnvelope
	}
	return blob, err
}

func OpenBrowser(key, data []byte) ([]byte, error) {
	public, err := PublicKey(key)
	if err != nil || len(data) < 1 || (data[0] != BrowserEnvelope && data[0] != PendingEnvelope && data[0] != LimitedEnvelope) {
		return nil, fmt.Errorf("invalid browser envelope")
	}
	offset := 1
	if data[0] == LimitedEnvelope {
		if _, err := ReadLimit(data); err != nil {
			return nil, err
		}
		offset = HeaderSize
	}
	out, ok := box.OpenAnonymous(nil, data[offset:], (*[32]byte)(public), (*[32]byte)(key))
	if !ok {
		return nil, fmt.Errorf("could not unlock browser profile")
	}
	if data[0] == LimitedEnvelope {
		return stripLimit(data[:offset], out)
	}
	if bytes.HasPrefix(out, []byte(limitTag)) {
		return nil, fmt.Errorf("missing profile status")
	}
	pending := bytes.HasPrefix(out, []byte(pendingTag))
	if pending != (data[0] == PendingEnvelope) {
		return nil, fmt.Errorf("invalid profile status")
	}
	if pending {
		out = out[len(pendingTag):]
	}
	return out, nil
}
