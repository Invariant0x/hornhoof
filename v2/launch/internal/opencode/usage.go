package opencode

import (
	"encoding/json"
	"errors"
	"math"
)

var errOverflow = errors.New("usage overflow")

type nativeCache struct {
	Read  *int64 `json:"read"`
	Write *int64 `json:"write"`
}

type nativeTokens struct {
	Total     *int64      `json:"total"`
	Input     *int64      `json:"input"`
	Output    *int64      `json:"output"`
	Reasoning *int64      `json:"reasoning"`
	Cache     nativeCache `json:"cache"`
}

type UsageBounds struct {
	Tokens     int64
	EarliestMs int64
	FutureMs   int64
}

func (t *nativeTokens) amount() (int64, bool, error) {
	var sum int64
	var present bool
	for _, p := range []*int64{t.Input, t.Output, t.Reasoning, t.Cache.Read, t.Cache.Write} {
		if p == nil {
			continue
		}
		present = true
		if *p < 0 || *p > math.MaxInt64-sum {
			return 0, false, errOverflow
		}
		sum += *p
	}
	if t.Total != nil {
		if *t.Total < 0 {
			return 0, false, errOverflow
		}
		return *t.Total, true, nil
	}
	if !present {
		return 0, false, nil
	}
	return sum, true, nil
}

func UsageBoundsWithin(data []byte, sinceMs, untilMs int64) (*UsageBounds, error) {
	return VisitUsageWithin(data, sinceMs, untilMs, nil)
}

func VisitUsageWithin(data []byte, sinceMs, untilMs int64, visit func(at int64, model string, tokens int64)) (*UsageBounds, error) {
	var archive struct {
		Messages []struct {
			Info struct {
				ID      string `json:"id"`
				Role    string `json:"role"`
				ModelID string `json:"modelID"`
				Time    struct {
					Completed int64 `json:"completed"`
				} `json:"time"`
				Tokens *nativeTokens `json:"tokens"`
			} `json:"info"`
		} `json:"messages"`
	}
	if err := json.Unmarshal(data, &archive); err != nil {
		return nil, err
	}
	seen := make(map[string]bool)
	var total int64
	found := false
	earliest := int64(0)
	future := int64(0)
	for _, msg := range archive.Messages {
		if msg.Info.Role != "assistant" {
			continue
		}
		if msg.Info.Time.Completed > untilMs {
			if future == 0 || msg.Info.Time.Completed < future {
				future = msg.Info.Time.Completed
			}
			continue
		}
		if msg.Info.Time.Completed < sinceMs {
			continue
		}
		if msg.Info.ID == "" || seen[msg.Info.ID] {
			continue
		}
		seen[msg.Info.ID] = true
		if msg.Info.Tokens == nil {
			continue
		}
		count, known, err := msg.Info.Tokens.amount()
		if err != nil {
			return nil, err
		}
		if !known {
			continue
		}
		if count > math.MaxInt64-total {
			return nil, errOverflow
		}
		total += count
		found = true
		if visit != nil {
			visit(msg.Info.Time.Completed, msg.Info.ModelID, count)
		}
		if earliest == 0 || msg.Info.Time.Completed < earliest {
			earliest = msg.Info.Time.Completed
		}
	}
	if !found {
		return nil, nil
	}
	return &UsageBounds{Tokens: total, EarliestMs: earliest, FutureMs: future}, nil
}
