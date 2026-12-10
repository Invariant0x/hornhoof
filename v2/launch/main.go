package main

import (
	"bytes"
	"crypto/sha256"
	_ "embed"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"time"
)

//go:embed OFL.txt
var fontLicense string

const address = ":8080"

var revision = "dev"
var identity = "Hornhoof V2 " + revision + "\n"

var catalog, page = readCatalog()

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
		io.WriteString(w, page)
	case "/OFL.txt":
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		io.WriteString(w, fontLicense)
	case "/worlds.json":
		w.Header().Set("Content-Type", "application/json")
		w.Write(catalog)
	case "/api/health":
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		io.WriteString(w, identity)
	default:
		if strings.HasPrefix(r.URL.Path, "/ui/") || strings.HasPrefix(r.URL.Path, "/worlds/") {
			data, err := assets.ReadFile(strings.TrimPrefix(r.URL.Path, "/"))
			if err == nil {
				w.Header().Set("Cache-Control", "private, no-cache")
				w.Header().Set("ETag", fmt.Sprintf(`"%x"`, sha256.Sum256(data)))
				http.ServeContent(w, r, r.URL.Path, time.Time{}, bytes.NewReader(data))
				return
			}
		}
		http.NotFound(w, r)
	}
}

func main() {
	server := &http.Server{Addr: address, Handler: http.HandlerFunc(serve), ReadHeaderTimeout: 5 * time.Second}
	if err := server.ListenAndServe(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
