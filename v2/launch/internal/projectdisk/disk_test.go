package projectdisk

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestDiskRetainsDataAndRejectsOverflow(t *testing.T) {
	name := filepath.Join(t.TempDir(), "project.disk")
	if err := os.WriteFile(name, nil, 0600); err != nil {
		t.Fatal(err)
	}
	const size = 128 << 10
	d, err := Open(name, size)
	if err != nil {
		t.Fatal(err)
	}
	if err = d.WriteFile("goal", []byte("Launch")); err != nil {
		t.Fatal(err)
	}
	if err = d.WriteFile("other", []byte(strings.Repeat("x", size))); err == nil {
		t.Fatal("disk overflow was accepted")
	}
	if err = d.Close(); err != nil {
		t.Fatal(err)
	}
	d, err = Open(name, size)
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	b, err := d.ReadFile("goal")
	if err != nil || string(b) != "Launch" {
		t.Fatal(string(b), err)
	}
	info, _ := os.Stat(name)
	if info.Size() != size {
		t.Fatalf("unexpected disk capacity %d", info.Size())
	}
	if extra, e := Open(name, size); e == nil {
		extra.Close()
		t.Fatal("a second writer opened the disk")
	}
}

func TestInterruptedFormatCanRetryButDamagedReadyDiskIsPreserved(t *testing.T) {
	path := filepath.Join(t.TempDir(), "project.disk")
	if e := os.WriteFile(path, []byte(initializing), 0600); e != nil {
		t.Fatal(e)
	}
	d, e := Open(path, 1<<20)
	if e != nil {
		t.Fatal(e)
	}
	d.Close()
	f, e := os.OpenFile(path, os.O_WRONLY, 0)
	if e != nil {
		t.Fatal(e)
	}
	if _, e = f.WriteAt(make([]byte, 2*block), block); e != nil {
		t.Fatal(e)
	}
	f.Close()
	if d, e = Open(path, 1<<20); e == nil {
		d.Close()
		t.Fatal("damaged data was reformatted")
	}
}
