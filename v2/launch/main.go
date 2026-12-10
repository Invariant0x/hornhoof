package main

import (
	"bytes"
	"crypto/sha256"
	_ "embed"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"runtime"
	"strings"
	"time"
)

//go:embed OFL.txt
var fontLicense string

const address = "127.0.0.1:18472"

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

func show(url string) {
	fmt.Println("  " + url)
	var cmd *exec.Cmd
	switch {
	case runtime.GOOS == "darwin":
		cmd = exec.Command("open", url)
	case runtime.GOOS == "windows" || os.Getenv("WSL_DISTRO_NAME") != "":
		cmd = exec.Command("rundll32.exe", "url.dll,FileProtocolHandler", url)
	case os.Getenv("DISPLAY") != "" || os.Getenv("WAYLAND_DISPLAY") != "":
		cmd = exec.Command("xdg-open", url)
	default:
		return
	}
	if err := cmd.Start(); err != nil {
		fmt.Println("  Open the address above in your browser.")
		return
	}
	go func() {
		if err := cmd.Wait(); err != nil {
			fmt.Println("  Open the address above in your browser.")
		}
	}()
}

func main() {
	url := "http://" + address + "/"
	listener, err := net.Listen("tcp4", address)
	if err != nil {
		client := &http.Client{Timeout: 2 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
		resp, checkErr := client.Get(url + "api/health")
		if checkErr == nil {
			body, _ := io.ReadAll(io.LimitReader(resp.Body, 80))
			resp.Body.Close()
			if strings.HasPrefix(string(body), "Hornhoof V2 ") && string(body) != identity {
				fmt.Fprintln(os.Stderr, "An earlier version of Hornhoof is open. Press Ctrl+C in its terminal, then run the install command again.")
				os.Exit(1)
			}
			if resp.StatusCode == 200 && string(body) == identity {
				fmt.Println("  Hornhoof is already running.")
				show(url)
				return
			}
		}
		fmt.Fprintln(os.Stderr, "Could not start Hornhoof:", err)
		os.Exit(1)
	}
	server := &http.Server{Handler: http.HandlerFunc(serve), ReadHeaderTimeout: 5 * time.Second}
	fmt.Println("  [OK] Hornhoof is ready. Press Ctrl+C to stop.")
	show(url)
	if err := server.Serve(listener); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
