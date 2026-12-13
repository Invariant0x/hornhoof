package device

import (
	"encoding/json"
	"reflect"
	"testing"
)

func TestRPCModelOptions(t *testing.T) {
	tests := []struct {
		name string
		raw  json.RawMessage
		want []ModelOption
	}{
		{
			name: "displayName mapped to Name",
			raw:  json.RawMessage(`{"data":[{"model":"m1","displayName":"My Model","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"}]}`),
			want: []ModelOption{{ID: "m1", Name: "My Model", Efforts: []string{"low"}, DefaultEffort: "low"}},
		},
		{
			name: "model field used as ID",
			raw:  json.RawMessage(`{"data":[{"model":"actual-id","displayName":"X","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"}]}`),
			want: []ModelOption{{ID: "actual-id", Name: "X", Efforts: []string{"low"}, DefaultEffort: "low"}},
		},
		{
			name: "hidden excluded",
			raw:  json.RawMessage(`{"data":[{"model":"vis","displayName":"Visible","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"},{"model":"hid","displayName":"Hidden","hidden":true,"supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high"}]}`),
			want: []ModelOption{{ID: "vis", Name: "Visible", Efforts: []string{"low"}, DefaultEffort: "low"}},
		},
		{
			name: "duplicate model deduped",
			raw:  json.RawMessage(`{"data":[{"model":"dup","displayName":"First","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"},{"model":"dup","displayName":"Second","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high"}]}`),
			want: []ModelOption{{ID: "dup", Name: "First", Efforts: []string{"low"}, DefaultEffort: "low"}},
		},
		{
			name: "default effort mapped",
			raw:  json.RawMessage(`{"data":[{"model":"m","displayName":"M","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"}],"defaultReasoningEffort":"medium"}]}`),
			want: []ModelOption{{ID: "m", Name: "M", Efforts: []string{"low", "medium"}, DefaultEffort: "medium"}},
		},
		{
			name: "missing efforts yields empty",
			raw:  json.RawMessage(`{"data":[{"model":"bare","displayName":"Bare","hidden":false}]}`),
			want: []ModelOption{{ID: "bare", Name: "Bare"}},
		},
		{
			name: "blank displayName rejected",
			raw:  json.RawMessage(`{"data":[{"model":"blank","displayName":"","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"low"}]}`),
			want: nil,
		},
		{
			name: "minimal effort retained",
			raw:  json.RawMessage(`{"data":[{"model":"min","displayName":"Min","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"minimal"}],"defaultReasoningEffort":"minimal"}]}`),
			want: []ModelOption{{ID: "min", Name: "Min", Efforts: []string{"minimal"}, DefaultEffort: "minimal"}},
		},
		{
			name: "default not in efforts yields empty default",
			raw:  json.RawMessage(`{"data":[{"model":"nd","displayName":"ND","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"}],"defaultReasoningEffort":"high"}]}`),
			want: []ModelOption{{ID: "nd", Name: "ND", Efforts: []string{"low"}}},
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := codexRPCOptions(tt.raw)
			if !reflect.DeepEqual(got, tt.want) {
				t.Fatalf("got %+v, want %+v", got, tt.want)
			}
		})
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
