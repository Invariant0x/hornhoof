package tracker

import (
	"errors"
	"io/fs"
	"testing"
)

type testStore struct {
	data []byte
	fail bool
}

func (d *testStore) ReadFile(key string) ([]byte, error) {
	if key != file || d.data == nil {
		return nil, fs.ErrNotExist
	}
	return d.data, nil
}
func (d *testStore) WriteFile(_ string, data []byte) error {
	if d.fail {
		return errors.New("disk full")
	}
	d.data = data
	return nil
}

func TestFailedCommitPreservesTheLastAcknowledgedGoal(t *testing.T) {
	d := &testStore{}
	s := Store{Disk: d}
	v := 0
	b, err := s.Apply(Change{Action: "create", Version: &v, Step: Step{Title: "Original", Criterion: "Receipt"}}, "")
	if err != nil {
		t.Fatal(err)
	}
	d.fail = true
	_, err = s.Apply(Change{Action: "edit", Version: &b.Version, Goal: b.Goals[0].ID, Step: Step{Title: "Unwritten", Criterion: "New check"}}, "")
	if err == nil {
		t.Fatal("accepted a failed write")
	}
	fresh := Store{Disk: d}
	for _, store := range []*Store{&s, &fresh} {
		got, err := store.Read()
		if err != nil || got.Version != 1 || got.Goals[0].Title != "Original" {
			t.Fatal("uncommitted goal escaped", err)
		}
	}
}
func TestNestedProgressCountsOnlyLeafOutcomes(t *testing.T) {
	b := Board{Goals: []Goal{{ID: "root"}, {ID: "a", Parent: "root"}, {ID: "b", Parent: "root", Accepted: true}, {ID: "c", Parent: "a", Accepted: true}, {ID: "d", Parent: "a", Result: "Needs review"}}}
	counts := b.Progress()
	if counts["root"] != (Status{"plan", 2, 3}) || counts["a"] != (Status{"plan", 1, 2}) || counts["d"].State != "review" {
		t.Fatal(counts)
	}
}
