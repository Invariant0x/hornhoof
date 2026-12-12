package plan

import (
	"bytes"
	"errors"
)

const bindDomainTag = "hornhoof/v1;profile="

var (
	ErrInvalidProfileID = errors.New("invalid profile id")
	ErrBindingMismatch  = errors.New("profile binding mismatch")
)

func bindPrefix(id string) []byte {
	return []byte(bindDomainTag + id + "\x00")
}

// Keep the original archive format for existing accounts. Named accounts share a
// provider key, so seal their full identity inside the authenticated payload.
func BindProfile(id string, data []byte) []byte {
	if ProviderID(id) == id {
		return data
	}
	return append(bindPrefix(id), data...)
}

func UnbindProfile(id string, data []byte) ([]byte, error) {
	base := ProviderID(id)
	if base == "" {
		return nil, ErrInvalidProfileID
	}
	if base == id {
		if bytes.HasPrefix(data, []byte(bindDomainTag)) {
			return nil, ErrBindingMismatch
		}
		return data, nil
	}
	rest, found := bytes.CutPrefix(data, bindPrefix(id))
	if !found {
		return nil, ErrBindingMismatch
	}
	return rest, nil
}
