package plan

import (
	"bytes"
	"errors"
	"io/fs"
	"testing"
)

type fakeStore struct {
	data []byte
	fail bool
}

func (f *fakeStore) ReadFile(name string) ([]byte, error) {
	if f.data == nil {
		return nil, fs.ErrNotExist
	}
	return f.data, nil
}

func (f *fakeStore) WriteFile(name string, data []byte) error {
	if f.fail {
		return errors.New("disk full")
	}
	f.data = bytes.Clone(data)
	return nil
}

func TestCatalogRoundTrip(t *testing.T) {
	store := &fakeStore{}
	cat, err := OpenCatalog(store)
	if err != nil {
		t.Fatal("open:", err)
	}
	if len(cat.Providers()) != len(Providers) {
		t.Fatalf("expected %d defaults, got %d", len(Providers), len(cat.Providers()))
	}

	base := Providers[0]
	p, err := cat.Add(base.ID, "My Custom")
	if err != nil {
		t.Fatal("add:", err)
	}
	if p.ProviderID != base.ID {
		t.Fatalf("expected ProviderID %q, got %q", base.ID, p.ProviderID)
	}
	if p.Name != "My Custom" {
		t.Fatalf("expected name %q, got %q", "My Custom", p.Name)
	}
	if p.Method != base.Method {
		t.Fatal("method mismatch")
	}
	if p.Custom != base.Custom {
		t.Fatalf("expected Custom=%v, got %v", base.Custom, p.Custom)
	}

	cat2, err := OpenCatalog(store)
	if err != nil {
		t.Fatal("reopen:", err)
	}
	restored, ok := cat2.Lookup(p.ID)
	if !ok {
		t.Fatal("lookup after reopen failed")
	}
	if restored != p {
		t.Fatalf("mismatch: %+v vs %+v", restored, p)
	}

	_, err = cat.Add(base.ID, "my custom")
	if !errors.Is(err, ErrDuplicateName) {
		t.Fatalf("expected ErrDuplicateName, got %v", err)
	}

	store.fail = true
	_, err = cat.Add(base.ID, "Fail Entry")
	if err == nil {
		t.Fatal("expected write error")
	}
	if len(cat.Providers()) != len(Providers)+1 {
		t.Fatalf("snapshot changed after write failure: got %d", len(cat.Providers()))
	}
}
