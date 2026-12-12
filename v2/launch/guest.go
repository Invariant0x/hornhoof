package main

import (
	"net/http"
	"strings"
)

func (t *companyService) public(host string) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("X-Frame-Options", "DENY")
		w.Header().Set("X-Robots-Tag", "noindex")
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Strict-Transport-Security", "max-age=31536000")
		if r.Host != host {
			result(w, 403, nil)
			return
		}
		if r.Method != "GET" && r.Method != "HEAD" && r.Header.Get("Origin") != "https://"+host {
			result(w, 403, nil)
			return
		}
		path := r.URL.Path
		if path == "/" || strings.HasPrefix(path, "/invite/") {
			if r.Method != "GET" && r.Method != "HEAD" {
				result(w, 405, nil)
				return
			}
			pageRequest := r.Clone(r.Context())
			pageRequest.URL.Path = "/"
			serve(w, pageRequest)
			return
		}
		if strings.HasPrefix(path, "/ui/") || strings.HasPrefix(path, "/worlds/") {
			serve(w, r)
			return
		}
		if path == "/auth/login" || path == "/auth/accept" || path == "/auth/logout" {
			t.authenticate(w, r)
			return
		}
		who, ok := t.access.viewer(r)
		if !ok {
			result(w, 401, nil)
			return
		}
		switch {
		case path == "/api/company" && r.Method == "GET":
			c, ok := t.company(w)
			if !ok {
				return
			}
			result(w, 200, map[string]any{"company": c, "remote": true})
		case path == "/api/team" || strings.HasPrefix(path, "/api/team/") || strings.HasPrefix(path, "/api/agents/"):
			t.teamRequest(w, r, who, false)
		default:
			result(w, 403, nil)
		}
	})
}
func (t *companyService) authenticate(w http.ResponseWriter, r *http.Request) {
	if r.Method != "POST" {
		result(w, 405, nil)
		return
	}
	cookie := http.Cookie{Name: sessionCookie, Path: "/", HttpOnly: true, Secure: true, SameSite: http.SameSiteStrictMode, MaxAge: 86400}
	if r.URL.Path == "/auth/logout" {
		if err := t.access.logout(r); err != nil {
			result(w, 500, nil)
			return
		}
		cookie.MaxAge = -1
	} else {
		var in struct{ Email, Password, Name, Token string }
		if !decode(w, r, &in) {
			return
		}
		var token string
		var s int
		if r.URL.Path == "/auth/accept" {
			token, s = t.access.acceptInvitation(in.Token, in.Email, in.Password, in.Name)
		} else {
			token, s = t.access.login(in.Email, in.Password)
		}
		if s != 200 {
			result(w, s, nil)
			return
		}
		cookie.Value = token
	}
	http.SetCookie(w, &cookie)
	result(w, 204, nil)
}
