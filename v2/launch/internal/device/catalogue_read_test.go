package device

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

func TestCatalogueRejectsMalformedCache(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "models_cache.json"), []byte(`not json`), 0600); err != nil {
		t.Fatal(err)
	}
	c := client{home: dir}
	_, err := c.listOptions(context.Background(), "codex")
	if err == nil {
		t.Fatal("expected error for malformed cache")
	}
}

func TestCatalogueRejectsSymlinkCache(t *testing.T) {
	dir := t.TempDir()
	valid := filepath.Join(dir, "valid.json")
	data := []byte(`{"models":[{"slug":"ok","display_name":"Ok","visibility":"list"}]}`)
	if err := os.WriteFile(valid, data, 0600); err != nil {
		t.Fatal(err)
	}
	link := filepath.Join(dir, "models_cache.json")
	if err := os.Symlink(valid, link); err != nil {
		t.Fatal(err)
	}
	c := client{home: dir}
	_, err := c.listOptions(context.Background(), "codex")
	if err == nil {
		t.Fatal("expected error for symlinked cache")
	}
}

func TestCatalogueCancelledContext(t *testing.T) {
	dir := t.TempDir()
	c := client{home: dir}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	_, err := c.listOptions(ctx, "antigravity")
	if err == nil {
		t.Fatal("expected error for cancelled context")
	}
}

func TestCatalogueAppServer(t *testing.T) {
	dir := t.TempDir()
	bin := filepath.Join(dir, "client")
	mock := `#!/bin/sh
set -eu
test "$1" = app-server
read -r one
case "$one" in *initialize*) echo '{"id":1,"result":{}}';; *) exit 1;; esac
read -r two
case "$two" in *initialized*) :;; *) exit 2;; esac
read -r three
case "$three" in *model/list*) echo '{"id":2,"result":{"nextCursor":null,"data":[{"id":"x-display","model":"m-native","displayName":"A","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"high"},{"reasoningEffort":"medium"}],"defaultReasoningEffort":"medium","description":"private fixture"}]}}';; *) exit 3;; esac
`
	if err := os.WriteFile(bin, []byte(mock), 0700); err != nil {
		t.Fatal(err)
	}
	c := client{home: dir, bin: bin}
	got, err := c.listOptions(context.Background(), "codex")
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 || got[0].ID != "m-native" {
		t.Fatalf("unexpected result: %v", got)
	}
}
