package device

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"time"
)

func (c client) listOptions(ctx context.Context, provider string) ([]ModelOption, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	switch provider {
	case "codex":
		return c.codexListOptions(ctx)
	case "antigravity":
		return c.antigravityListOptions(ctx)
	default:
		return nil, errors.New("unknown provider")
	}
}

func (c client) codexListOptions(ctx context.Context) ([]ModelOption, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	path := filepath.Join(c.home, "models_cache.json")
	fi, err := os.Lstat(path)
	if err != nil {
		if os.IsNotExist(err) {
			raw, qErr := c.codexQuery(ctx, "model/list", map[string]any{"limit": 60, "includeHidden": false})
			if qErr != nil {
				return nil, qErr
			}
			opts := codexRPCOptions(raw)
			if len(opts) == 0 {
				return nil, errors.New("no valid models")
			}
			return opts, nil
		}
		return nil, err
	}
	if !fi.Mode().IsRegular() {
		return nil, errors.New("not a regular file")
	}
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	fi2, err := f.Stat()
	if err != nil {
		return nil, err
	}
	if !os.SameFile(fi, fi2) {
		return nil, errors.New("file changed during open")
	}
	raw, err := io.ReadAll(io.LimitReader(f, (2<<20)+1))
	if err != nil {
		return nil, err
	}
	if len(raw) > 2<<20 {
		return nil, errors.New("file too large")
	}
	opts := codexOptions(raw)
	if len(opts) == 0 {
		return nil, errors.New("no valid models")
	}
	return opts, nil
}

type rpcModelEntry struct {
	Model                     string `json:"model"`
	DisplayName               string `json:"displayName"`
	Hidden                    bool   `json:"hidden"`
	SupportedReasoningEfforts []struct {
		ReasoningEffort string `json:"reasoningEffort"`
	} `json:"supportedReasoningEfforts"`
	DefaultReasoningEffort string `json:"defaultReasoningEffort"`
}

func codexRPCOptions(raw json.RawMessage) []ModelOption {
	var resp struct {
		Data []rpcModelEntry `json:"data"`
	}
	if err := json.Unmarshal(raw, &resp); err != nil {
		return nil
	}
	var out []ModelOption
	seen := make(map[string]bool)
	for _, m := range resp.Data {
		if m.Hidden || !validID(m.Model) || !validName(m.DisplayName) {
			continue
		}
		var levels []string
		for _, e := range m.SupportedReasoningEfforts {
			if s := sanitizeEffort(e.ReasoningEffort); s != "" {
				levels = append(levels, s)
			}
		}
		out = appendNormalized(out, seen, normalizedRow{
			id:      m.Model,
			name:    m.DisplayName,
			efforts: levels,
			def:     sanitizeEffort(m.DefaultReasoningEffort),
		})
		if len(out) >= 60 {
			break
		}
	}
	return out
}

func (c client) antigravityListOptions(ctx context.Context) ([]ModelOption, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	actx, cancel := context.WithTimeout(ctx, 8*time.Second)
	defer cancel()
	cmd := c.command(actx, "models")
	cmd.Env = append(cmd.Env, "AGY_CLI_DISABLE_AUTO_UPDATE=true")
	cmd.Stderr = io.Discard
	pipe, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	data, readErr := io.ReadAll(io.LimitReader(pipe, (256<<10)+1))
	if readErr != nil || len(data) > 256<<10 {
		pipe.Close()
		cancel()
		_ = cmd.Wait()
		if readErr != nil {
			return nil, readErr
		}
		return nil, fmt.Errorf("output exceeds %d bytes", 256<<10)
	}
	runErr := cmd.Wait()
	if runErr != nil {
		return nil, runErr
	}
	if err := actx.Err(); err != nil {
		return nil, err
	}
	opts := antigravityOptions(string(data))
	if len(opts) == 0 {
		return nil, errors.New("no valid models")
	}
	return opts, nil
}
