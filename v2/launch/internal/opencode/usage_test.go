package opencode

import (
	"testing"
)

func TestUsageBoundsWithin(t *testing.T) {
	tests := []struct {
		name string
		data string
		want *int64
		err  bool
	}{
		{"basic", `{"messages":[{"info":{"role":"assistant","id":"a","time":{"completed":1000},"tokens":{"total":10}}},{"info":{"role":"assistant","id":"b","time":{"completed":2000},"tokens":{"total":20}}} ]}`, int64Ptr(30), false},
		{"dedup", `{"messages":[{"info":{"role":"assistant","id":"x","time":{"completed":1000},"tokens":{"total":5}}},{"info":{"role":"assistant","id":"x","time":{"completed":1000},"tokens":{"total":5}}} ]}`, int64Ptr(5), false},
		{"sum_fallback", `{"messages":[{"info":{"role":"assistant","id":"s","time":{"completed":1000},"tokens":{"input":3,"output":2,"reasoning":1,"cache":{"read":4,"write":1}}}} ]}`, int64Ptr(11), false},
		{"skips_user", `{"messages":[{"info":{"role":"user","id":"u","time":{"completed":1000},"tokens":{"total":99}}} ]}`, nil, false},
		{"time_boundary", `{"messages":[{"info":{"role":"assistant","id":"early","time":{"completed":999},"tokens":{"total":10}}},{"info":{"role":"assistant","id":"edge","time":{"completed":1000},"tokens":{"total":5}}},{"info":{"role":"assistant","id":"late","time":{"completed":2001},"tokens":{"total":10}}} ]}`, int64Ptr(5), false},
		{"negative_total", `{"messages":[{"info":{"role":"assistant","id":"neg","time":{"completed":1000},"tokens":{"total":-1}}} ]}`, nil, true},
		{"no_tokens", `{"messages":[{"info":{"role":"assistant","id":"nt","time":{"completed":1000}}} ]}`, nil, false},
		{"malformed_json", `{`, nil, true},
		{"empty_archive", `{}`, nil, false},
		{"explicit_zero_components", `{"messages":[{"info":{"role":"assistant","id":"z","time":{"completed":1000},"tokens":{"input":0,"output":0}}} ]}`, int64Ptr(0), false},
		{"explicit_zero_total", `{"messages":[{"info":{"role":"assistant","id":"z","time":{"completed":1000},"tokens":{"total":0}}} ]}`, int64Ptr(0), false},
		{"empty_tokens_object", `{"messages":[{"info":{"role":"assistant","id":"z","time":{"completed":1000},"tokens":{}}} ]}`, nil, false},
		{"overflow", `{"messages":[{"info":{"role":"assistant","id":"big","time":{"completed":1000},"tokens":{"input":9223372036854775807,"output":9223372036854775807,"reasoning":50}}} ]}`, nil, true},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			got, err := UsageBoundsWithin([]byte(tc.data), 1000, 2000)
			if tc.err {
				if err == nil {
					t.Fatal("expected error")
				}
				return
			}
			if err != nil {
				t.Fatalf("unexpected error: %v", err)
			}
			if tc.want == nil {
				if got != nil {
					t.Fatalf("want nil, got %d", got.Tokens)
				}
			} else {
				if got == nil || got.Tokens != *tc.want {
					t.Fatalf("want %d, got %v", *tc.want, got)
				}
			}
		})
	}
}

func int64Ptr(v int64) *int64 { return &v }
