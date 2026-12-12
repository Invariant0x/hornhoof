// Package projectdisk keeps project files in one fixed-capacity sparse image.
package projectdisk

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"strings"
	"sync"
	"syscall"

	"github.com/soypat/lfs"
)

const page = 512
const block = 4096
const initializing = "Hornhoof disk 1 P"
const ready = "Hornhoof disk 1 R"

var erased = bytes.Repeat([]byte{0xff}, block)

type device struct {
	*os.File
	size int64
}

func (d device) offset(p int64, n int) (int64, error) {
	if p < 0 || p > (d.size-block)/page {
		return 0, io.ErrShortWrite
	}
	off := block + p*page
	if int64(n) > d.size-off {
		return 0, io.ErrShortWrite
	}
	return off, nil
}
func (d device) ReadBlocks(b []byte, p int64) (int, error) {
	at, e := d.offset(p, len(b))
	if e != nil {
		return 0, e
	}
	return d.ReadAt(b, at)
}
func (d device) WriteBlocks(b []byte, p int64) (int, error) {
	at, e := d.offset(p, len(b))
	if e != nil {
		return 0, e
	}
	return d.WriteAt(b, at)
}
func (d device) EraseBlocks(p, n int64) error {
	if n != block/page {
		return fmt.Errorf("invalid erase size %d", n)
	}
	_, e := d.WriteBlocks(erased, p)
	return e
}

type Disk struct {
	file *os.File
	fs   lfs.FS
	mu   sync.Mutex
}

func Open(path string, size int64) (*Disk, error) {
	if size < 4*block || size%block != 0 || (size-block)/block > 0x7fffffff {
		return nil, fmt.Errorf("invalid disk capacity %d", size)
	}
	f, e := os.OpenFile(path, os.O_RDWR, 0)
	if e != nil {
		return nil, e
	}
	if e = syscall.Flock(int(f.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); e != nil {
		f.Close()
		return nil, fmt.Errorf("project disk is in use: %w", e)
	}
	d := &Disk{file: f}
	dev := device{f, size}
	if e = prepare(dev); e == nil {
		e = d.fs.Mount(dev, page, block, lfs.ModeRW)
	}
	if e != nil {
		f.Close()
		return nil, e
	}
	return d, nil
}

func prepare(d device) error {
	info, e := d.Stat()
	if e != nil {
		return e
	}
	header := make([]byte, len(ready))
	if info.Size() == 0 {
		if _, e = d.WriteAt([]byte(initializing), 0); e != nil {
			return e
		}
		if e = d.Sync(); e != nil {
			return e
		}
	} else {
		if _, e = d.ReadAt(header, 0); e != nil {
			return e
		}
		switch string(header) {
		case ready:
			if info.Size() != d.size {
				return fmt.Errorf("project disk size differs from configuration")
			}
			return nil
		case initializing:
		default:
			return errors.New("unrecognized project disk; existing data was preserved")
		}
	}
	// Publish the ready byte only after the sparse image and filesystem are durable.
	// An interrupted first format can be retried. An established disk is never reformatted.
	if e = d.Truncate(d.size); e != nil {
		return e
	}
	var format lfs.Formatter
	if e = format.Format(d, page, block, int((d.size-block)/block), lfs.FormatParams{}); e != nil {
		return e
	}
	if e = d.Sync(); e != nil {
		return e
	}
	if _, e = d.WriteAt([]byte("R"), int64(len(ready)-1)); e != nil {
		return e
	}
	return d.Sync()
}
func (d *Disk) Close() error { return errors.Join(d.fs.Unmount(), d.file.Close()) }
func (d *Disk) Exists(name string) (bool, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	var info lfs.FileInfo
	err := d.fs.Stat(name, &info)
	if errors.Is(err, os.ErrNotExist) {
		return false, nil
	}
	return err == nil, err
}
func (d *Disk) ReadFile(name string) ([]byte, error) {
	var data bytes.Buffer
	err := d.CopyTo(name, &data)
	return data.Bytes(), err
}
func (d *Disk) ReadPrefix(name string, size int64) (data []byte, err error) {
	err = d.read(name, func(f *lfs.File) error { var e error; data, e = io.ReadAll(io.LimitReader(f, size)); return e })
	return data, err
}
func (d *Disk) CopyTo(name string, dst io.Writer) error {
	return d.read(name, func(f *lfs.File) error { _, err := io.Copy(dst, f); return err })
}
func (d *Disk) read(name string, read func(*lfs.File) error) error {
	d.mu.Lock()
	defer d.mu.Unlock()
	var f lfs.File
	if err := d.fs.OpenFile(&f, name, lfs.ReadOnly); err != nil {
		return err
	}
	return errors.Join(read(&f), f.Close())
}
func (d *Disk) WriteFile(name string, data []byte) error {
	return d.CopyFrom(name, bytes.NewReader(data))
}
func (d *Disk) RemoveFile(name string) error {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.fs.Remove(name)
}
func (d *Disk) ListFiles(prefix string) ([]string, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	var dir lfs.Dir
	if err := d.fs.OpenDir(&dir, "/"); err != nil {
		return nil, err
	}
	var names []string
	err := dir.ForEachFile(func(info *lfs.FileInfo) error {
		if !info.IsDir() && strings.HasPrefix(info.Name(), prefix) {
			names = append(names, info.Name())
		}
		return nil
	})
	return names, errors.Join(err, dir.Close())
}

func (d *Disk) CopyFrom(name string, src io.Reader) error {
	d.mu.Lock()
	defer d.mu.Unlock()
	var f lfs.File
	tmp := name + ".new"
	if e := d.fs.OpenFile(&f, tmp, lfs.Create|lfs.Truncate|lfs.WriteOnly); e != nil {
		return e
	}
	_, e := io.Copy(&f, src)
	if e = errors.Join(e, f.Close()); e != nil {
		_ = d.fs.Remove(tmp)
		return e
	}
	return d.fs.Rename(tmp, name)
}
