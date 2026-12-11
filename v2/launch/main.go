package main

import (
	"bytes"
	"cmp"
	"crypto/rand"
	"crypto/sha256"
	_ "embed"
	"encoding/json"
	"fmt"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
	"github.com/Invariant0x/hornhoof/v2/launch/internal/projectdisk"
	"io"
	"mime"
	"net/http"
	"os"
	"path"
	"strconv"
	"strings"
	"time"
)

//go:embed OFL.txt
var fontLicense string

const address = ":8080"

var identity = "Hornhoof V2 " + cmp.Or(os.Getenv("HORNHOOF_REVISION"), "dev") + "\n"

var packs, page = readCatalog()

func serve(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		w.Header().Set("Allow", "GET, HEAD")
		http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
		return
	}
	switch r.URL.Path {
	case "/":
		w.Header().Set("Cache-Control", "private, no-cache")
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Write(negotiateText(w, r, "/", []byte(page)))
	case "/OFL.txt":
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		io.WriteString(w, fontLicense)
	case "/worlds.json":
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(packs)
	case "/api/health":
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		io.WriteString(w, identity)
	default:
		if strings.HasPrefix(r.URL.Path, "/ui/") || strings.HasPrefix(r.URL.Path, "/worlds/") {
			data, err := assets.ReadFile(strings.TrimPrefix(r.URL.Path, "/"))
			if err == nil {
				ext := path.Ext(r.URL.Path)
				if ext == ".js" || ext == ".css" {
					w.Header().Set("Content-Type", mime.TypeByExtension(ext))
					data = negotiateText(w, r, r.URL.Path, data)
				}
				w.Header().Set("Cache-Control", "private, no-cache")
				w.Header().Set("ETag", fmt.Sprintf(`"%x"`, sha256.Sum256(data)))
				http.ServeContent(w, r, r.URL.Path, time.Time{}, bytes.NewReader(data))
				return
			}
		}
		http.NotFound(w, r)
	}
}

func routes(store projectStore, proof string) http.Handler { return newApplication(store, proof).local }
func newApplication(store projectStore, proof string) *application {
	mux := http.NewServeMux()
	mux.HandleFunc("/", serve)
	mux.HandleFunc("GET /{$}", func(w http.ResponseWriter, r *http.Request) {
		if localRequest(r) {
			exists, err := store.Exists("company.json")
			if err == nil && exists {
				w.Header().Add("Link", "</ui/runtime/chrome.css>; rel=preload; as=style")
				w.Header().Add("Link", "</api/company>; rel=preload; as=fetch; crossorigin")
				w.Header().Add("Link", "</api/orchestrator>; rel=preload; as=fetch; crossorigin")
				for _, link := range entryLinks {
					w.Header().Add("Link", link)
				}
			}
		}
		serve(w, r)
	})
	models := &agentModels{}
	team := &companyService{disk: store, proof: proof, models: models, rooms: map[string]*agentRoom{}, access: teamAccess{disk: store}}
	team.goals.Disk = store
	team.planning = make(chan struct{}, 1)
	team.link.init(store)
	room := team.room(teamAgent{ID: "orchestrator", Name: "Orchestrator"})
	mux.HandleFunc("/internal/model/", room.sessions.gateway)
	for _, scope := range []string{"mail", "tracker"} {
		mux.HandleFunc("/internal/agent-"+scope+"/", team.agentTools(scope))
	}
	models.onChange = team.discard
	mux.HandleFunc("/api/orchestrator", room.serve)
	mux.HandleFunc("/api/orchestrator/terminal", room.terminal)
	for _, path := range []string{"/api/team", "/api/team/", "/api/agents/", "/api/company/access"} {
		mux.HandleFunc(path, team.local)
	}

	mux.HandleFunc("/api/link-name", team.link.checkName)
	planRoutes(mux, store, proof, models)
	mux.HandleFunc("/api/company", companyHandler(store))
	return &application{local: mux, team: team}
}

func main() {
	if len(os.Args) == 2 && os.Args[1] == "release-link" {
		if err := releaseLocalLink(); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if len(os.Args) > 1 {
		unlock := os.Args[1] == "agent-unlock" && len(os.Args) == 5
		if (!unlock && (len(os.Args) != 4 || (os.Args[1] != "plan-grant" && os.Args[1] != "console-login" && os.Args[1] != "console-check"))) || !plan.Valid(os.Args[2]) {
			os.Exit(2)
		}
		secret, err := os.ReadFile(planProofFile)
		if err != nil || plan.Instance(string(secret)) != os.Args[3] {
			fmt.Fprintln(os.Stderr, "This sign-in command has expired. Reopen the subscription step.")
			os.Exit(1)
		}
		grant := plan.Grant(string(secret), os.Args[2])
		if unlock {
			if err := unlockAgent(os.Args[2], os.Args[4], grant); err != nil {
				fmt.Fprintln(os.Stderr, err)
				os.Exit(1)
			}
			return
		}
		if os.Args[1] != "plan-grant" {
			if err := consoleLogin(os.Args[2], grant, os.Args[1] == "console-check"); err != nil {
				fmt.Fprintln(os.Stderr, err)
				os.Exit(1)
			}
			return
		}
		fmt.Print(grant)
		return
	}
	size, err := strconv.ParseInt(os.Getenv("HORNHOOF_DISK_BYTES"), 10, 64)
	if err != nil {
		fmt.Fprintln(os.Stderr, "Invalid project disk capacity.")
		os.Exit(1)
	}
	disk, err := projectdisk.Open("/data/project.disk", size)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	defer disk.Close()
	proof := rand.Text()
	if err := os.WriteFile(planProofFile, []byte(proof), 0600); err != nil {
		fmt.Fprintln(os.Stderr, "Could not initialize machine sign-in.")
		os.Exit(1)
	}
	app := newApplication(disk, proof)
	app.team.resumeLink()
	server := &http.Server{Addr: address, Handler: app.local, ReadHeaderTimeout: 5 * time.Second}
	if err := server.ListenAndServe(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
