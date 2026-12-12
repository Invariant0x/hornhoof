package plan

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"slices"
)

const LimitedEnvelope byte = 4
const HeaderSize = 10 // Version, usage window, and Unix reset time.
const limitTag = "Hornhoof model usage limit\x00"

type UsageLimit struct {
	Window   string `json:"window"`
	ResetsAt int64  `json:"resetsAt,omitempty"`
}

var windows = [...]string{"usage", "five_hour", "seven_day", "model"}

func (l UsageLimit) Error() string { return "the provider reported a usage limit" }

func ReadLimit(header []byte) (UsageLimit, error) {
	if len(header) < HeaderSize || header[0] != LimitedEnvelope || int(header[1]) >= len(windows) {
		return UsageLimit{}, fmt.Errorf("invalid limit header")
	}
	reset := binary.BigEndian.Uint64(header[2:HeaderSize])
	if reset > 253402300799 {
		return UsageLimit{}, fmt.Errorf("invalid limit reset time")
	}
	return UsageLimit{windows[header[1]], int64(reset)}, nil
}

// The visible status and its encrypted copy travel in one atomic profile record.
func SealLimited(public, data []byte, l UsageLimit) ([]byte, error) {
	index := slices.Index(windows[:], l.Window)
	if index < 0 {
		return nil, fmt.Errorf("unsupported usage window")
	}
	header := make([]byte, HeaderSize)
	header[0] = LimitedEnvelope
	header[1] = byte(index)
	binary.BigEndian.PutUint64(header[2:], uint64(l.ResetsAt))
	if _, err := ReadLimit(header); err != nil {
		return nil, err
	}
	payload := append([]byte(limitTag), header...)
	sealed, err := SealBrowser(public, append(payload, data...))
	if err != nil {
		return nil, err
	}
	if int64(len(sealed)+HeaderSize-1) > MaxProfile {
		return nil, fmt.Errorf("profile exceeds limit")
	}
	return append(header, sealed[1:]...), nil
}
func stripLimit(header, data []byte) ([]byte, error) {
	prefix := append([]byte(limitTag), header...)
	if !bytes.HasPrefix(data, prefix) {
		return nil, fmt.Errorf("invalid sealed limit status")
	}
	return data[len(prefix):], nil
}
