package main

import (
	"github.com/Invariant0x/hornhoof/v2/launch/internal/projectdisk"
	"os"
	"path/filepath"
	"testing"
)

func testDisk(t *testing.T) *projectdisk.Disk {
	t.Helper()
	path := filepath.Join(t.TempDir(), "project.disk")
	if e := os.WriteFile(path, nil, 0600); e != nil {
		t.Fatal(e)
	}
	file, e := projectdisk.Open(path, 1<<20)
	if e != nil {
		t.Fatal(e)
	}
	t.Cleanup(func() { file.Close() })
	return file
}
