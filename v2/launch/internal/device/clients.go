// Package device runs only pinned provider clients in the project's private runtime directory.
package device

import (
	"archive/tar"
	"compress/gzip"
	"context"
	"crypto/sha256"
	_ "embed"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
)

type Store interface {
	CopyTo(string, io.Writer) error
	CopyFrom(string, io.Reader) error
	WriteFile(string, []byte) error
}
type clientFile struct {
	URL, Member, SHA256 string
	Bytes               int64
}

//go:embed clients.json
var pinned []byte

//go:embed kimi-package.json
var kimiPackage []byte
var clients map[string]clientFile

func init() {
	if err := json.Unmarshal(pinned, &clients); err != nil {
		panic(err)
	}
}

// Verify the executable itself, including after restoring a project backup.
func Executable(ctx context.Context, store Store, dir, name string) (string, error) {
	id := name
	if name != "kimi" {
		id += "-" + runtime.GOARCH
	}
	client, ok := clients[id]
	if !ok {
		return "", fmt.Errorf("unsupported client")
	}
	path := filepath.Join(dir, name)
	f, err := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_RDWR, 0700)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	dest := io.MultiWriter(f, h)
	cache := "client-" + name
	if err = store.CopyTo(cache, dest); err == nil && hex.EncodeToString(h.Sum(nil)) == client.SHA256 {
		return path, nil
	}
	if err = f.Truncate(0); err != nil {
		return "", err
	}
	if _, err = f.Seek(0, 0); err != nil {
		return "", err
	}
	h.Reset()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, client.URL, nil)
	if err != nil {
		return "", err
	}
	clientHTTP := http.Client{CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	res, err := clientHTTP.Do(req)
	if err != nil {
		return "", err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return "", fmt.Errorf("client download returned %d", res.StatusCode)
	}
	gz, err := gzip.NewReader(io.LimitReader(res.Body, 160<<20))
	if err != nil {
		return "", err
	}
	defer gz.Close()
	archive := tar.NewReader(io.LimitReader(gz, 512<<20))
	for {
		item, err := archive.Next()
		if err != nil {
			return "", err
		}
		if item.Name != client.Member {
			continue
		}
		if !item.FileInfo().Mode().IsRegular() || item.Size != client.Bytes {
			return "", fmt.Errorf("unexpected client file")
		}
		if _, err = io.CopyN(dest, archive, client.Bytes); err != nil {
			return "", err
		}
		break
	}
	if hex.EncodeToString(h.Sum(nil)) != client.SHA256 {
		return "", fmt.Errorf("client checksum mismatch")
	}
	if _, err = f.Seek(0, 0); err != nil {
		return "", err
	}
	if err = store.CopyFrom(cache, f); err != nil {
		return "", err
	}
	return path, nil
}
