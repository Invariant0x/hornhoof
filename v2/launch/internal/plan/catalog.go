package plan

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"strings"
	"sync"
	"unicode"
	"unicode/utf8"
)

type Store interface {
	ReadFile(string) ([]byte, error)
	WriteFile(string, []byte) error
}

var (
	ErrInvalidConnection = errors.New("invalid connection")
	ErrDuplicateName     = errors.New("duplicate name")
)

type connEntry struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}

type Catalog struct {
	mu    sync.Mutex
	store Store
	provs []Provider
}

func OpenCatalog(store Store) (*Catalog, error) {
	c := &Catalog{store: store, provs: append([]Provider{}, Providers...)}
	data, err := store.ReadFile("connections.json")
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return c, nil
		}
		return nil, err
	}
	if len(data) == 0 {
		return nil, fmt.Errorf("connections.json: empty")
	}
	var entries []connEntry
	if err := json.Unmarshal(data, &entries); err != nil {
		return nil, fmt.Errorf("connections.json: %w", err)
	}
	if entries == nil {
		return nil, fmt.Errorf("connections.json: null")
	}
	for _, e := range entries {
		p, err := c.validateEntry(e)
		if err != nil {
			return nil, err
		}
		c.provs = append(c.provs, p)
	}
	return c, nil
}

func (c *Catalog) Providers() []Provider {
	c.mu.Lock()
	defer c.mu.Unlock()
	return append([]Provider{}, c.provs...)
}

func (c *Catalog) Lookup(id string) (Provider, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	for _, p := range c.provs {
		if p.ID == id {
			return p, true
		}
	}
	return Provider{}, false
}

func (c *Catalog) Add(base, name string) (Provider, error) {
	c.mu.Lock()
	defer c.mu.Unlock()

	raw := make([]byte, 12)
	if _, err := rand.Read(raw); err != nil {
		return Provider{}, fmt.Errorf("random: %w", err)
	}
	e := connEntry{ID: base + "." + hex.EncodeToString(raw), Name: strings.TrimSpace(name)}
	p, err := c.validateEntry(e)
	if err != nil {
		return Provider{}, err
	}

	entries := make([]connEntry, 0, len(c.provs)-len(Providers)+1)
	for _, prov := range c.provs[len(Providers):] {
		entries = append(entries, connEntry{ID: prov.ID, Name: prov.Name})
	}
	entries = append(entries, connEntry{ID: p.ID, Name: p.Name})
	data, err := json.Marshal(entries)
	if err != nil {
		return Provider{}, fmt.Errorf("marshal: %w", err)
	}
	if err := c.store.WriteFile("connections.json", data); err != nil {
		return Provider{}, fmt.Errorf("write: %w", err)
	}

	c.provs = append(c.provs, p)
	return p, nil
}

func (c *Catalog) validateEntry(e connEntry) (Provider, error) {
	bp := baseProvider(e.ID)
	base := bp.ID
	if base == "" || base == e.ID {
		return Provider{}, ErrInvalidConnection
	}
	if !utf8.ValidString(e.Name) || utf8.RuneCountInString(e.Name) > 60 || len(e.Name) == 0 || strings.TrimSpace(e.Name) != e.Name {
		return Provider{}, ErrInvalidConnection
	}
	if strings.IndexFunc(e.Name, unicode.IsControl) >= 0 {
		return Provider{}, ErrInvalidConnection
	}
	for _, p := range c.provs {
		if strings.EqualFold(p.Name, e.Name) {
			return Provider{}, ErrDuplicateName
		}
		if p.ID == e.ID {
			return Provider{}, ErrDuplicateName
		}
	}
	return Provider{
		ID: e.ID, Name: e.Name,
		Method: bp.Method, ProviderID: base, Custom: bp.Custom,
	}, nil
}
