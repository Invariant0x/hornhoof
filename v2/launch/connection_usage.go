package main

import (
	"math"
	"strings"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
)

type usageReading struct {
	Tokens int64 `json:"tokens"`
}

type usageCacheEntry struct {
	tokens       int64
	earliestMs   int64
	futureMs     int64
	measuredAtMs int64
}

type usageCache struct {
	mu      sync.Mutex
	entries map[string]usageCacheEntry
}

func (c *usageCache) readArchive(store projectStore, f string, since, until int64) (usageCacheEntry, bool, error) {
	if e, ok := c.entries[f]; ok {
		if e.measuredAtMs <= until && e.earliestMs >= since && (e.futureMs == 0 || e.futureMs > until) {
			return e, true, nil
		}
		delete(c.entries, f)
	}
	data, err := store.ReadFile(f)
	if err != nil {
		return usageCacheEntry{}, false, err
	}
	bounds, err := opencode.UsageBoundsWithin(data, since, until)
	if err != nil {
		return usageCacheEntry{}, false, err
	}
	if bounds == nil {
		return usageCacheEntry{}, false, nil
	}
	e := usageCacheEntry{
		tokens:       bounds.Tokens,
		earliestMs:   bounds.EarliestMs,
		futureMs:     bounds.FutureMs,
		measuredAtMs: until,
	}
	if len(c.entries) < 2048 {
		c.entries[f] = e
	}
	return e, true, nil
}

func (t *companyService) connectionUsage(now time.Time) map[string]usageReading {
	if t.models.catalog == nil {
		return nil
	}
	files, err := t.disk.ListFiles("session-")
	if err != nil {
		return nil
	}
	since := now.Add(-30 * 24 * time.Hour).UnixMilli()
	until := now.UnixMilli()

	t.usageCache.mu.Lock()
	defer t.usageCache.mu.Unlock()

	if t.usageCache.entries == nil {
		t.usageCache.entries = make(map[string]usageCacheEntry)
	}

	totals := map[string]int64{}
	invalid := map[string]bool{}

	for _, f := range files {
		if !strings.HasSuffix(f, ".json") {
			continue
		}
		name := strings.TrimSuffix(f, ".json")
		if strings.HasSuffix(name, ".new") {
			continue
		}
		idx := strings.LastIndex(name, "-")
		if idx < 0 || idx == len(name)-1 {
			continue
		}
		id := name[idx+1:]
		if _, ok := t.models.catalog.Lookup(id); !ok {
			continue
		}
		if invalid[id] {
			continue
		}
		e, hit, err := t.usageCache.readArchive(t.disk, f, since, until)
		if err != nil {
			invalid[id] = true
			continue
		}
		if !hit {
			continue
		}
		if e.tokens > math.MaxInt64-totals[id] {
			invalid[id] = true
			continue
		}
		totals[id] += e.tokens
	}

	result := make(map[string]usageReading)
	for id, tok := range totals {
		if invalid[id] {
			continue
		}
		result[id] = usageReading{Tokens: tok}
	}
	return result
}
