package device

import (
	"archive/tar"
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"time"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

type Step struct {
	Stage string `json:"stage"`
	URL   string `json:"url,omitempty"`
	Code  string `json:"code,omitempty"`
}
type confirmation struct{ nonempty bool }

func (r *confirmation) Write(p []byte) (int, error) {
	r.nonempty = r.nonempty || len(bytes.TrimSpace(p)) > 0
	return len(p), nil
}

type client struct {
	bin, home string
	args      []string
}

func (c client) command(ctx context.Context, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, c.bin, append(append([]string{}, c.args...), args...)...)
	cmd.Dir = c.home
	cmd.Env = []string{"HOME=" + c.home, "CODEX_HOME=" + c.home, "KIMI_CODE_HOME=" + c.home, "TMPDIR=" + c.home, "TERM=dumb", "NO_COLOR=1", "PATH=/usr/bin:/bin", "LANG=C.UTF-8"}
	cmd.WaitDelay = 2 * time.Second
	return cmd
}

var codePattern = regexp.MustCompile(`^[A-Za-z0-9-]{4,16}$`)

func challenge(id, link, code string) (Step, error) {
	u, err := url.Parse(link)
	if err != nil || u.Scheme != "https" || u.User != nil || u.Port() != "" || !codePattern.MatchString(code) {
		return Step{}, errors.New("invalid device prompt")
	}
	host := u.Hostname()
	ok := id == "codex" && host == "auth.openai.com" && u.Path == "/codex/device"
	if id == "kimi" {
		ok = host == "kimi.com" || strings.HasSuffix(host, ".kimi.com") || host == "kimi.ai" || strings.HasSuffix(host, ".kimi.ai")
	}
	if !ok {
		return Step{}, errors.New("unexpected verification site")
	}
	return Step{"waiting", u.String(), code}, nil
}

const rawInitialize = `{"id":1,"method":"initialize","params":{"clientInfo":{"name":"hornhoof","version":"2"}}}`

func (c client) codexQuery(ctx context.Context, method string, params any) (json.RawMessage, error) {
	ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	in, out, cmd, err := c.startAppServer(ctx)
	if err != nil {
		return nil, err
	}
	defer func() { cancel(); in.Close(); cmd.Wait() }()
	send := func(msg string) error { _, err := io.WriteString(in, msg+"\n"); return err }
	if err = send(rawInitialize); err != nil {
		return nil, err
	}
	lines := newJSONLines(out)
	for lines.Scan() {
		var msg struct {
			ID     int
			Result json.RawMessage
			Error  json.RawMessage
		}
		if err = json.Unmarshal(lines.Bytes(), &msg); err != nil {
			return nil, err
		}
		if len(msg.Error) > 0 && string(msg.Error) != "null" {
			return nil, errors.New("Codex returned an error")
		}
		if msg.ID == 1 {
			if err = send(`{"method":"initialized"}`); err != nil {
				return nil, err
			}
			req := map[string]any{"id": 2, "method": method}
			if params != nil {
				req["params"] = params
			}
			data, err := json.Marshal(req)
			if err != nil {
				return nil, err
			}
			if err = send(string(data)); err != nil {
				return nil, err
			}
		} else if msg.ID == 2 {
			if len(msg.Result) == 0 || string(msg.Result) == "null" {
				return nil, errors.New("Codex returned empty result")
			}
			return msg.Result, nil
		}
	}
	return nil, errors.New("Codex ended before response")
}

func (c client) codexRates(ctx context.Context) (RateSnapshot, error) {
	result, err := c.codexQuery(ctx, "account/rateLimits/read", nil)
	if err != nil {
		return RateSnapshot{}, err
	}
	snap := codexWindows(result)
	if len(snap.Windows) == 0 {
		return RateSnapshot{}, errors.New("rate limits unavailable")
	}
	return snap, nil
}

func (c client) codex(ctx context.Context, show func(Step)) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	in, out, cmd, err := c.startAppServer(ctx)
	if err != nil {
		return err
	}
	defer func() { cancel(); in.Close(); cmd.Wait() }()
	send := func(msg string) error { _, err := io.WriteString(in, msg+"\n"); return err }
	if err = send(rawInitialize); err != nil {
		return err
	}
	lines := newJSONLines(out)
	var loginID string
	for lines.Scan() {
		var msg struct {
			ID     int
			Method string
			Error  json.RawMessage
			Result struct{ LoginID, VerificationURL, UserCode string }
			Params struct {
				LoginID string
				Success bool
			}
		}
		if err = json.Unmarshal(lines.Bytes(), &msg); err != nil {
			return err
		}
		if len(msg.Error) > 0 && string(msg.Error) != "null" {
			return errors.New("Codex did not accept sign-in")
		}
		switch {
		case msg.ID == 1:
			if err = send(`{"method":"initialized"}`); err != nil {
				return err
			}
			if err = send(`{"id":2,"method":"account/login/start","params":{"type":"chatgptDeviceCode"}}`); err != nil {
				return err
			}
		case msg.ID == 2:
			s, err := challenge("codex", msg.Result.VerificationURL, msg.Result.UserCode)
			if err != nil || msg.Result.LoginID == "" {
				return errors.New("missing Codex device code")
			}
			loginID = msg.Result.LoginID
			show(s)
		case msg.Method == "account/login/completed" && loginID != "" && msg.Params.LoginID == loginID:
			if !msg.Params.Success {
				return errors.New("Codex sign-in did not complete")
			}
			return nil
		}
	}
	return errors.New("Codex ended before sign-in")
}

func (c client) startAppServer(ctx context.Context) (io.WriteCloser, io.Reader, *exec.Cmd, error) {
	cmd := c.command(ctx, "app-server", "-c", `cli_auth_credentials_store="file"`)
	in, err := cmd.StdinPipe()
	if err != nil {
		return nil, nil, nil, err
	}
	out, err := cmd.StdoutPipe()
	if err != nil {
		return nil, nil, nil, err
	}
	if err = cmd.Start(); err != nil {
		return nil, nil, nil, err
	}
	return in, out, cmd, nil
}

func newJSONLines(r io.Reader) *bufio.Scanner {
	s := bufio.NewScanner(r)
	s.Buffer(make([]byte, 4096), 1<<20)
	return s
}

func (c client) kimi(ctx context.Context, show func(Step)) error {
	ctx, stop := context.WithCancel(ctx)
	cmd := c.command(ctx, "login", "--region", "global")
	out, err := cmd.StderrPipe()
	if err != nil {
		stop()
		return err
	}
	if err = cmd.Start(); err != nil {
		stop()
		return err
	}
	var link string
	scan := bufio.NewScanner(out)
	for scan.Scan() {
		line := strings.TrimSpace(scan.Text())
		if _, v, ok := strings.Cut(line, "Opening browser for Kimi device login: "); ok {
			link = strings.TrimSpace(v)
		}
		if _, v, ok := strings.Cut(line, "enter code: "); ok {
			s, e := challenge("kimi", link, strings.TrimSpace(v))
			if e != nil {
				stop()
				cmd.Wait()
				return e
			}
			show(s)
		}
	}
	if scan.Err() != nil {
		stop()
	}
	err = cmd.Wait()
	stop()
	return errors.Join(scan.Err(), err)
}

func profileEntry(id, rel string) (auth, keep bool) {
	auth = id == "codex" && rel == "auth.json" || id == "kimi" && strings.HasPrefix(rel, "credentials/")
	if id == "claude" {
		auth = rel == ".credentials.json"
	}
	if id == "antigravity" {
		var base string
		if rest, ok := strings.CutPrefix(rel, ".gemini/antigravity-cli/"); ok {
			base = rest
		} else if rest, ok := strings.CutPrefix(rel, ".config/antigravity/"); ok {
			base = rest
		}
		if base != "" && !strings.Contains(base, "/") && !strings.Contains(base, "\\") {
			n := strings.ToLower(base)
			auth = strings.Contains(n, "token") || strings.Contains(n, "oauth") || strings.Contains(n, "cred") || strings.Contains(n, "secret") || n == "jetski_state.pbtxt"
		}
	}
	return auth, auth || (id == "kimi" && rel == "config.toml") || (id == "claude" && rel == ".claude.json")
}

// Only the native client's sign-in files travel to the machine vault.
func profile(home, id string) ([]byte, error) {
	var b bytes.Buffer
	gz := gzip.NewWriter(&b)
	tw := tar.NewWriter(gz)
	var total int64
	var credentials bool
	err := filepath.WalkDir(home, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(home, path)
		if err != nil {
			return err
		}
		if d.IsDir() {
			if rel == "." || (id == "kimi" && (rel == "credentials" || strings.HasPrefix(rel, "credentials/"))) || (id == "antigravity" && (rel == ".gemini" || rel == ".config" || rel == ".gemini/antigravity-cli" || rel == ".config/antigravity")) {
				return nil
			}
			return fs.SkipDir
		}
		auth, keep := profileEntry(id, rel)
		if !keep {
			return nil
		}
		info, err := d.Info()
		if err != nil {
			return err
		}
		total += info.Size()
		if !info.Mode().IsRegular() || total > plan.MaxProfile {
			return errors.New("invalid profile file")
		}
		f, err := os.Open(path)
		if err != nil {
			return err
		}
		defer f.Close()
		if err = tw.WriteHeader(&tar.Header{Name: rel, Mode: 0600, Size: info.Size()}); err != nil {
			return err
		}
		_, err = io.CopyN(tw, f, info.Size())
		credentials = credentials || auth
		return err
	})
	if err = errors.Join(err, tw.Close(), gz.Close()); err != nil {
		return nil, err
	}
	if !credentials {
		return nil, errors.New("provider did not save credentials")
	}
	return b.Bytes(), nil
}

func Run(ctx context.Context, store Store, public []byte, connectionID string, show func(Step), report func(RateSnapshot, []byte, []byte)) (string, error) {
	id := plan.ProviderID(connectionID)
	if plan.LoginMethod(connectionID) != plan.DeviceLogin {
		return "storage", errors.New("not a device login")
	}
	dir, err := os.MkdirTemp("", "hornhoof-login-")
	if err != nil {
		return "storage", err
	}
	defer os.RemoveAll(dir)
	c := client{home: filepath.Join(dir, "home")}
	if err = os.Mkdir(c.home, 0700); err != nil {
		return "storage", err
	}
	name := "codex"
	if id == "kimi" {
		name = "node"
	}
	c.bin, err = Executable(ctx, store, dir, name)
	if err != nil {
		return "download", err
	}
	if id == "kimi" {
		path, err := Executable(ctx, store, dir, "kimi")
		if err != nil {
			return "download", err
		}
		// Node uses the extension to choose the ES module loader.
		if err = os.Rename(path, path+".mjs"); err != nil {
			return "storage", err
		}
		if err = os.WriteFile(filepath.Join(dir, "package.json"), kimiPackage, 0600); err != nil {
			return "storage", err
		}
		c.args = []string{path + ".mjs"}
	}
	show(Step{Stage: "requesting"})
	if id == "codex" {
		err = c.codex(ctx, show)
	} else {
		err = c.kimi(ctx, show)
	}
	if err != nil {
		return "authorization", err
	}
	show(Step{Stage: "checking"})
	verify, cancel := context.WithTimeout(ctx, 90*time.Second)
	defer cancel()
	var check *exec.Cmd
	if id == "codex" {
		check = c.command(verify, "exec", "--skip-git-repo-check", "--ephemeral", "--sandbox", "read-only", "Reply OK.")
	} else {
		check = c.command(verify, "--print", "--prompt=Reply OK.", "--output-format", "text")
	}
	var reply confirmation
	check.Stdout = &reply
	if err = check.Run(); err != nil {
		return "verification", err
	}
	if !reply.nonempty {
		return "verification", errors.New("provider returned no reply")
	}
	var snapshot RateSnapshot
	if id == "codex" {
		snapshot, _ = c.codexRates(ctx)
	}
	archive, err := profile(c.home, id)
	if err != nil {
		return "storage", err
	}
	defer clear(archive)
	sealed, err := plan.SealBrowser(public, plan.BindProfile(connectionID, archive))
	if err != nil {
		return "storage", err
	}
	if err = ctx.Err(); err != nil {
		return "cancelled", err
	}
	if err = store.WriteFile(plan.ProfileFile(connectionID), sealed); err != nil {
		return "saved", err
	}
	if report != nil {
		report(snapshot, archive, sealed)
	}
	return "saved", nil
}
