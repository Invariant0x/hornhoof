package device

import (
	"encoding/json"
	"testing"
)

func TestRPCDisplayNameMappedToName(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"m1","displayName":"My Model","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || got[0].Name != "My Model" {
		t.Fatalf("displayName not mapped to Name: %+v", got)
	}
}

func TestRPCModelFieldUsedAsID(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"actual-id","displayName":"X","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || got[0].ID != "actual-id" {
		t.Fatalf("model field not used as ID: %+v", got)
	}
}

func TestRPCHiddenExcluded(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"vis","displayName":"Visible","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"},{"model":"hid","displayName":"Hidden","hidden":true,"supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || got[0].ID != "vis" {
		t.Fatalf("hidden model not excluded: %+v", got)
	}
}

func TestRPCDuplicateModelDeduped(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"dup","displayName":"First","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"},{"model":"dup","displayName":"Second","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 {
		t.Fatalf("duplicate not deduped: %+v", got)
	}
}

func TestRPCDefaultEffortMapped(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"m","displayName":"M","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"}],"defaultReasoningEffort":"medium"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || got[0].DefaultEffort != "medium" {
		t.Fatalf("default effort not mapped: %+v", got)
	}
}

func TestRPCMissingEffortsEmpty(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"bare","displayName":"Bare","hidden":false}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || len(got[0].Efforts) != 0 {
		t.Fatalf("missing efforts should yield empty: %+v", got)
	}
}

func TestRPCBlankDisplayNameRejected(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"blank","displayName":"","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 0 {
		t.Fatalf("blank displayName should reject model: %+v", got)
	}
}

func TestRPCMinimalEffortRetained(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"min","displayName":"Min","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"minimal"}],"defaultReasoningEffort":"minimal"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || len(got[0].Efforts) != 1 || got[0].Efforts[0] != "minimal" {
		t.Fatalf("minimal effort not retained: %+v", got)
	}
}

func TestRPCNoDefaultIfNotOffered(t *testing.T) {
	raw := json.RawMessage(`{"data":[{"model":"nd","displayName":"ND","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"high"}]}`)
	got := codexRPCOptions(raw)
	if len(got) != 1 || got[0].DefaultEffort != "" {
		t.Fatalf("default not in efforts should be empty: %+v", got)
	}
}

func TestRPCCacheEffortOrderingParity(t *testing.T) {
	cache := codexOptions([]byte(`{"models":[{"slug":"s","visibility":"list","display_name":"S","supported_reasoning_levels":[{"effort":"xhigh"},{"effort":"low"},{"effort":"minimal"}],"default_reasoning_level":"low"}]}`))
	rpc := codexRPCOptions(json.RawMessage(`{"data":[{"model":"s","displayName":"S","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"minimal"},{"reasoningEffort":"low"},{"reasoningEffort":"xhigh"}],"defaultReasoningEffort":"low"}]}`))
	if len(cache) != 1 || len(rpc) != 1 {
		t.Fatal("expected one model from each")
	}
	if cache[0].ID != rpc[0].ID || cache[0].Name != rpc[0].Name || cache[0].DefaultEffort != rpc[0].DefaultEffort {
		t.Fatalf("cache vs rpc mismatch: cache=%+v rpc=%+v", cache[0], rpc[0])
	}
	if len(cache[0].Efforts) != len(rpc[0].Efforts) {
		t.Fatalf("effort count mismatch: cache=%v rpc=%v", cache[0].Efforts, rpc[0].Efforts)
	}
	for i := range cache[0].Efforts {
		if cache[0].Efforts[i] != rpc[0].Efforts[i] {
			t.Fatalf("effort order mismatch at %d: cache=%v rpc=%v", i, cache[0].Efforts, rpc[0].Efforts)
		}
	}
}
