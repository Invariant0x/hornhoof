package main

import (
	"math"
	"strings"
	"sync"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/opencode"
)

const usageWindow = 30 * 24 * time.Hour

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
	mu       sync.Mutex
	entries  map[string]usageCacheEntry
	revision uint64
}

func usageArchiveID(f string) string {
	if !strings.HasPrefix(f, "session-") {
		return ""
	}
	if !strings.HasSuffix(f, ".json") {
		return ""
	}
	name := strings.TrimSuffix(f, ".json")
	if strings.HasSuffix(name, ".new") {
		return ""
	}
	idx := strings.LastIndex(name, "-")
	if idx < 0 || idx == len(name)-1 {
		return ""
	}
	return name[idx+1:]
}

func (c *usageCache) invalidate(filename string) {
	c.mu.Lock()
	c.revision++
	delete(c.entries, filename)
	c.mu.Unlock()
}

func (c *usageCache) readArchive(store projectStore, f string, since, until int64) (usageCacheEntry, bool, error) {
	c.mu.Lock()
	if e, ok := c.entries[f]; ok {
		if e.measuredAtMs <= until && e.earliestMs >= since && (e.futureMs == 0 || e.futureMs > until) {
			c.mu.Unlock()
			return e, true, nil
		}
		delete(c.entries, f)
	}
	rev := c.revision
	c.mu.Unlock()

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

	c.mu.Lock()
	if c.revision == rev && len(c.entries) < 2048 {
		// revision guard: a concurrent invalidate bumps revision, preventing a stale read from overwriting a newer checkpoint
		if c.entries == nil {
			c.entries = make(map[string]usageCacheEntry)
		}
		c.entries[f] = e
	}
	c.mu.Unlock()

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
	since := now.Add(-usageWindow).UnixMilli()
	until := now.UnixMilli()

	totals := map[string]int64{}
	invalid := map[string]bool{}

	for _, f := range files {
		id := usageArchiveID(f)
		if id == "" {
			continue
		}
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
