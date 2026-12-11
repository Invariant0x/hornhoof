package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Use the production image and transport. Substitute only the external provider's interactive account approval.
func TestMachineSubscriptionLifecycle(t *testing.T) {
	manager := os.Getenv("HORNHOOF_TEST_MANAGER")
	if manager == "" || os.Getenv("HORNHOOF_TEST_PLAN_LOGIN") != "1" {
		t.Skip("requires a disposable engine and the pinned provider runner")
	}
	name := fmt.Sprintf("qa-plan-%x", time.Now().UnixNano())
	run := func(args ...string) {
		t.Helper()
		c := exec.Command(manager, args...)
		if out, e := c.CombinedOutput(); e != nil {
			t.Fatalf("%s: %v", out, e)
		}
	}
	run("create", name, "50", "1")
	t.Cleanup(func() {
		c := exec.Command(manager, "delete", name)
		c.Stdin = strings.NewReader(name + "\n")
		if out, e := c.CombinedOutput(); e != nil {
			t.Errorf("cleanup: %s %v", out, e)
		}
	})
	find := func() project {
		t.Helper()
		ps, e := projects()
		if e != nil {
			t.Fatal(e)
		}
		for _, p := range ps {
			if p.name == name {
				return p
			}
		}
		t.Fatal("missing project")
		return project{}
	}
	p := find()
	state := func() (string, []string) {
		t.Helper()
		r, e := http.Get(localURL(p.port) + "api/plans")
		if e != nil {
			t.Fatal(e)
		}
		defer r.Body.Close()
		var s struct {
			Instance  string
			Connected []string
		}
		if e = json.NewDecoder(r.Body).Decode(&s); e != nil {
			t.Fatal(e)
		}
		return s.Instance, s.Connected
	}
	instance, connected := state()
	if len(connected) != 0 {
		t.Fatal(connected)
	}
	provider := "codex"
	grant, e := docker("exec", p.id, "/hornhoof", "plan-grant", provider, instance)
	if e != nil {
		t.Fatal(e)
	}
	key, release, e := profileKey(p, provider)
	if e != nil {
		t.Fatal(e)
	}
	defer release()
	if _, unlock, e := profileKey(p, provider); e == nil {
		unlock()
		t.Fatal("parallel sign-in acquired the same machine key")
	}
	const original = "import {adapterFor} from '/app/apps/node/dist/providers/index.js';"
	const fake = `import {adapterFor as originalAdapter} from '/app/apps/node/dist/providers/index.js';
import {readFileSync,writeFileSync,existsSync} from 'node:fs';
function adapterFor(provider,opts) {
 const real=originalAdapter(provider,opts);
 if(typeof real.login!=='function'||typeof real.install!=='function') throw Error();
 const file=opts.home+'/fixture-auth';
 return {install:async()=>{}, oneCall:async()=>({ok:true,result:'OK'}), loggedIn:async()=>existsSync(file)&&readFileSync(file,'utf8')==='fixture-only',
 login:async()=>{writeFileSync(file,'fixture-only',{mode:0o600})}};
}`
	script := strings.Replace(planLogin, original, fake, 1)
	if script == planLogin {
		t.Fatal("sign-in fixture not installed")
	}
	if e = runPlanLogin(p, provider, key, grant, planRunner, script, false, false); e != nil {
		t.Fatal(e)
	}
	_, connected = state()
	if strings.Join(connected, ",") != "codex" {
		t.Fatal(connected)
	}
	v := planVault{localURL(p.port) + "api/plan-profile/codex", grant, key}
	archive, _, e := v.load(context.Background())
	if e != nil || len(archive) == 0 {
		t.Fatal("profile could not reopen", e)
	}
	bad := v
	bad.key = bytes.Repeat([]byte{0}, 32)
	if _, _, e := bad.load(context.Background()); e == nil {
		t.Fatal("profile opened with another machine key")
	}
	file, _ := configPath(name)
	if _, e = os.Stat(filepath.Join(filepath.Dir(file), "plan.key")); e != nil {
		t.Fatal(e)
	}
	// Rechecking an existing profile must succeed without prompting again.
	recheck := strings.Replace(script, "writeFileSync(file,'fixture-only',{mode:0o600})", "throw Error('unexpected sign-in')", 1)
	if e = runPlanLogin(p, provider, key, grant, planRunner, recheck, false, false); e != nil {
		t.Fatal(e)
	}
	before, _, e := v.load(context.Background())
	if e != nil {
		t.Fatal(e)
	}
	if e = runPlanLogin(p, provider, key, grant, planRunner, "process.exit(1)", false, true); e == nil {
		t.Fatal("failed sign-in reported success")
	}
	after, _, e := v.load(context.Background())
	if e != nil || !bytes.Equal(before, after) {
		t.Fatal("failed attempt changed previous profile")
	}
	run("restart", name)
	p = find()
	if _, e = docker("exec", p.id, "/hornhoof", "plan-grant", provider, instance); e == nil {
		t.Fatal("expired command accepted")
	}
	_, connected = state()
	if strings.Join(connected, ",") != "codex" {
		t.Fatal("lost plan on restart")
	}
}
