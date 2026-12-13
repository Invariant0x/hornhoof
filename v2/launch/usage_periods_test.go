package main

import (
	"encoding/json"
	"fmt"
	"testing"
	"time"
)

func TestUsagePeriods(t *testing.T) {
	d, a := trackerProject(t)
	now := time.Now().UTC()
	msg := func(id string, at time.Time, tokens string) string {
		return fmt.Sprintf(`{"info":{"id":%q,"role":"assistant","time":{"completed":%d},%s}}`, id, at.UnixMilli(), tokens)
	}
	tok := `"tokens":{"total":100,"input":60,"output":30,"cache":{"read":5,"write":5}}`
	v := fmt.Sprintf(`{"messages":[%s,%s,%s,%s]}`,
		msg("u1", now.Add(-2*time.Hour), tok),
		msg("u2", now.Add(-240*time.Hour), `"tokens":{"total":50}`),
		msg("u3", now.Add(-960*time.Hour), `"tokens":{"total":30}`),
		msg("u4", now.Add(-time.Hour), `"tokens":null`),
	)
	if err := d.WriteFile(archiveName("local_model"), []byte(v)); err != nil {
		t.Fatal(err)
	}
	v2 := fmt.Sprintf(`{"messages":[%s]}`, msg("x1", now, `"tokens":{"total":777}`))
	if err := d.WriteFile(archiveName("custom_api"), []byte(v2)); err != nil {
		t.Fatal(err)
	}
	r := roomCall(a.local, "GET", "/api/team/connections/local_model/usage", "")
	if r.Code != 200 {
		t.Fatalf("status %d", r.Code)
	}
	var out struct {
		Total   int64 `json:"total"`
		Periods map[string]struct {
			Total     int64 `json:"total"`
			CacheRead int64 `json:"cacheRead"`
			NoData    int64 `json:"noData"`
		} `json:"periods"`
	}
	if err := json.Unmarshal(r.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	if out.Total != 150 {
		t.Fatalf("total %d", out.Total)
	}
	w := out.Periods["week"]
	if w.Total != 100 || w.CacheRead != 5 || w.NoData != 1 {
		t.Fatalf("week %+v", w)
	}
	if out.Periods["month"].Total != 150 {
		t.Fatalf("month %d", out.Periods["month"].Total)
	}
	if out.Periods["all"].Total != 180 {
		t.Fatalf("all %d", out.Periods["all"].Total)
	}
}
