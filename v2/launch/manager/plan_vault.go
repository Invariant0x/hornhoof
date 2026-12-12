package main

import (
	"bytes"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"io"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"time"
)

func planKeyFile(file string) string { return filepath.Join(filepath.Dir(file), "plan.key") }

func profileKey(p project, provider string) ([]byte, func(), error) {
	file, err := configPath(p.name)
	if err != nil {
		return nil, nil, err
	}
	unlock, err := lockProject(configLockPath(file))
	if err != nil {
		return nil, nil, err
	}
	defer unlock()
	if _, err = os.Stat(file); err != nil {
		return nil, nil, err
	}
	keyFile := planKeyFile(file)
	key, err := machineProfileKey(keyFile)
	if err != nil {
		return nil, nil, err
	}
	release, err := lockProject(keyFile)
	if err != nil {
		return nil, nil, fmt.Errorf("another subscription sign-in is in progress: %w", err)
	}
	return plan.ScopedKey(key, plan.ProviderID(provider)), release, nil
}

func machineProfileKey(keyFile string) ([]byte, error) {
	key, err := os.ReadFile(keyFile)
	if errors.Is(err, os.ErrNotExist) {
		key = make([]byte, 32)
		if _, err = rand.Read(key); err == nil {
			err = writeFile(keyFile, key)
		}
	}
	if err != nil {
		return nil, err
	}
	if len(key) != 32 {
		return nil, fmt.Errorf("invalid machine profile key")
	}
	return key, nil
}

type launchKeys struct{ profiles, link string }

func projectLaunchKeys(file string) (launchKeys, error) {
	key, err := machineProfileKey(planKeyFile(file))
	if err != nil {
		return launchKeys{}, err
	}
	keys := map[string][]byte{}
	for _, p := range plan.Providers {
		public, err := plan.PublicKey(plan.ScopedKey(key, p.ID))
		if err != nil {
			return launchKeys{}, err
		}
		keys[p.ID] = public
	}
	data, err := json.Marshal(keys)
	return launchKeys{string(data), base64.StdEncoding.EncodeToString(plan.ScopedKey(key, "public-link"))}, err
}

type planVault struct {
	url, grant string
	key        []byte
}

func (v planVault) request(ctx context.Context, method string, data []byte) (*http.Response, error) {
	r, err := http.NewRequestWithContext(ctx, method, v.url, bytes.NewReader(data))
	if err != nil {
		return nil, err
	}
	r.Header.Set("Authorization", "Bearer "+v.grant)
	// A larger profile can take longer than a health probe on a busy disk.
	client := http.Client{Timeout: 30 * time.Second, Transport: localHTTP.Transport, CheckRedirect: localHTTP.CheckRedirect}
	return client.Do(r)
}
func (v planVault) cipher() (cipher.AEAD, error) {
	block, err := aes.NewCipher(v.key)
	if err != nil {
		return nil, err
	}
	return cipher.NewGCMWithRandomNonce(block)
}
func (v planVault) load(ctx context.Context) ([]byte, [32]byte, error) {
	res, err := v.request(ctx, http.MethodGet, nil)
	if err != nil {
		return nil, [32]byte{}, err
	}
	defer res.Body.Close()
	if res.StatusCode == 404 {
		return nil, [32]byte{}, nil
	}
	if res.StatusCode != 200 {
		return nil, [32]byte{}, fmt.Errorf("project rejected the sign-in command (%d); reopen the subscription step", res.StatusCode)
	}
	b, err := io.ReadAll(io.LimitReader(res.Body, plan.MaxProfile+1))
	if err != nil {
		return nil, [32]byte{}, err
	}
	if len(b) > 0 && int64(len(b)) <= plan.MaxProfile && (b[0] == plan.BrowserEnvelope || b[0] == plan.PendingEnvelope || b[0] == plan.LimitedEnvelope) {
		plain, e := plan.OpenBrowser(v.key, b)
		if e != nil {
			return nil, [32]byte{}, e
		}
		plain, e = plan.UnbindProfile(path.Base(v.url), plain)
		return plain, sha256.Sum256(b), e
	}
	gcm, err := v.cipher()
	if err != nil {
		return nil, [32]byte{}, err
	}
	if int64(len(b)) > plan.MaxProfile || len(b) < plan.EnvelopeSize || b[0] != plan.EnvelopeVersion {
		return nil, [32]byte{}, fmt.Errorf("invalid saved sign-in")
	}
	plain, err := gcm.Open(nil, nil, b[1:], nil)
	if err != nil {
		return nil, [32]byte{}, fmt.Errorf("could not unlock the saved sign-in on this machine")
	}
	plain, err = plan.UnbindProfile(path.Base(v.url), plain)
	return plain, sha256.Sum256(b), err
}
func (v planVault) save(ctx context.Context, data []byte) error {
	gcm, err := v.cipher()
	if err != nil {
		return err
	}
	sealed := gcm.Seal([]byte{plan.EnvelopeVersion}, nil, plan.BindProfile(path.Base(v.url), data), nil)
	res, err := v.request(ctx, http.MethodPut, sealed)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 204 {
		return fmt.Errorf("project could not store the sign-in (%d)", res.StatusCode)
	}
	return nil
}

func (v planVault) progress(stage string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	res, err := v.request(ctx, http.MethodPost, []byte(stage))
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 204 {
		return fmt.Errorf("project rejected the progress update (%d)", res.StatusCode)
	}
	return nil
}

// Mark the account busy before reading it so a disconnect cannot race a restore.
func (v planVault) startConsole(restore bool) ([]byte, error) {
	if err := v.progress("connecting"); err != nil {
		return nil, err
	}
	if !restore {
		return nil, nil
	}
	archive, _, err := v.load(context.Background())
	if err == nil && len(archive) == 0 {
		err = fmt.Errorf("saved sign-in is unavailable")
	}
	if err != nil {
		v.progress("failed")
	}
	return archive, err
}
