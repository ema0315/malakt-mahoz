package main

import (
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

const user = "q7xk2mvp"
const secret = "z4w9tn6c"

func desktop(t *testing.T, pages http.Handler) string {
	t.Helper()
	for name, value := range map[string]string{"TMPDIR": "/tmp", "GH_TOKEN": "", "GITHUB_TOKEN": "", "GH_HOST": "", "GH_REPO": ""} {
		t.Setenv(name, value)
	}
	folder := t.TempDir()
	socket := filepath.Join(folder, "s")
	door, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	server := &http.Server{Handler: pages}
	go server.Serve(door)
	t.Cleanup(func() { server.Close() })
	if err := os.WriteFile(filepath.Join(folder, "config.yml"), fmt.Appendf(nil, "version: 1\nhttp_unix_socket: %s\n", socket), 0o600); err != nil {
		t.Fatal(err)
	}
	return folder
}

func signed() secrets { return secrets{hub: {user: secret}} }

func answers(t *testing.T, seen *[]string, body string) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		*seen = append(*seen, r.Method+" "+r.URL.Path+" "+r.Header.Get("Authorization"))
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprint(w, body)
	})
}

func TestACommandReadsWithTheGivenAccount(t *testing.T) {
	var seen []string
	folder := desktop(t, answers(t, &seen, `{"login":"q7xk2mvp"}`))
	told := run(request{ID: "a", Folder: folder, Args: []string{"api", "user", "--jq", ".login"}, Secrets: signed()})
	if told.Code != 0 || told.Output != user+"\n" || told.User != user || told.Changed {
		t.Fatalf("%+v", told)
	}
	if !slices.Equal(seen, []string{"GET /user token " + secret}) {
		t.Fatal(seen)
	}
	saved, _ := os.ReadFile(filepath.Join(folder, "hosts.yml"))
	if !strings.Contains(string(saved), user) || strings.Contains(string(saved), secret) {
		t.Fatalf("%s", saved)
	}
}

func TestAListIsColoredInTheGivenColumnsAndTabbedWithoutThem(t *testing.T) {
	list := `{"data":{"repository":{"hasIssuesEnabled":true,"issues":{"totalCount":1,"nodes":[{"number":7,"title":"吾輩は猫である。","state":"OPEN","updatedAt":"2020-01-01T00:00:00Z","labels":{"nodes":[],"totalCount":0}}],"pageInfo":{"hasNextPage":false,"endCursor":""}}}}}`
	var seen []string
	folder := desktop(t, answers(t, &seen, list))
	ask := request{ID: "a", Folder: folder, Args: []string{"issue", "list", "-R", "h8d3/m5r2"}, Secrets: signed()}
	plain := run(ask)
	if plain.Output != "7\tOPEN\t吾輩は猫である。\t\t2020-01-01T00:00:00Z\n" {
		t.Fatalf("%+v", plain)
	}
	ask.Columns = 44
	wide := run(ask)
	if !strings.Contains(wide.Output, "Showing 1 of 1 open issue in h8d3/m5r2") || !strings.Contains(wide.Output, "\x1b[0;32m#7") {
		t.Fatalf("%q", wide.Output)
	}
}

func TestAPageToOpenComesBackAsALink(t *testing.T) {
	var seen []string
	folder := desktop(t, answers(t, &seen, `{}`))
	told := run(request{ID: "a", Folder: folder, Args: []string{"browse", "7", "-R", "h8d3/m5r2"}, Secrets: signed()})
	if told.Code != 0 || !slices.Equal(told.Links, []string{"https://github.com/h8d3/m5r2/issues/7"}) {
		t.Fatalf("%+v", told)
	}
}

func TestSigningOutHandsBackNoAccount(t *testing.T) {
	var seen []string
	folder := desktop(t, answers(t, &seen, `{}`))
	told := run(request{ID: "a", Folder: folder, Args: []string{"auth", "logout"}, Secrets: signed()})
	if told.Code != 0 || told.User != "" || len(told.Secrets) != 0 || !told.Changed {
		t.Fatalf("%+v", told)
	}
}

func TestAnAccountRemovedFromTheAppIsForgotten(t *testing.T) {
	var seen []string
	folder := desktop(t, answers(t, &seen, `{}`))
	ask := request{ID: "a", Folder: folder, Args: []string{"auth", "token"}, Secrets: signed()}
	if told := run(ask); told.Output != secret+"\n" {
		t.Fatalf("%+v", told)
	}
	ask.Secrets = nil
	if told := run(ask); told.Code == 0 || told.User != "" || strings.Contains(told.Output, secret) {
		t.Fatalf("%+v", told)
	}
}

func door(t *testing.T, open <-chan struct{}) http.Handler {
	pages := http.NewServeMux()
	send := func(w http.ResponseWriter, body any) {
		w.Header().Set("Content-Type", "application/json; charset=utf-8")
		json.NewEncoder(w).Encode(body)
	}
	pages.HandleFunc("/login/device/code", func(w http.ResponseWriter, r *http.Request) {
		send(w, map[string]any{"device_code": "k3v8", "user_code": "R6TB-2WQX", "verification_uri": "https://github.com/login/device", "expires_in": 900, "interval": 1})
	})
	pages.HandleFunc("/login/oauth/access_token", func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-open:
			send(w, map[string]any{"access_token": secret, "token_type": "bearer", "scope": "repo,read:org,gist"})
		default:
			send(w, map[string]any{"error": "authorization_pending"})
		}
	})
	pages.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("X-Oauth-Scopes", "repo, read:org, gist")
		send(w, map[string]any{"data": map[string]any{"viewer": map[string]any{"login": user}}})
	})
	return pages
}

func shown(t *testing.T, id, text string) {
	t.Helper()
	for range 100 {
		if strings.Contains(desk.said(id), text) {
			return
		}
		time.Sleep(50 * time.Millisecond)
	}
	t.Fatalf("%q", desk.said(id))
}

func TestSigningInShowsTheCodeWhileItWaitsAndHandsBackTheAccount(t *testing.T) {
	open := make(chan struct{})
	folder := desktop(t, door(t, open))
	done := make(chan answer)
	go func() { done <- run(request{ID: "in", Folder: folder, Args: []string{"auth", "login"}}) }()
	shown(t, "in", "one-time code: R6TB-2WQX")
	shown(t, "in", "https://github.com/login/device")
	if told := run(request{ID: "b", Folder: folder, Args: []string{"--version"}}); told.Code != 0 {
		t.Fatalf("%+v", told)
	}
	close(open)
	told := <-done
	if told.Code != 0 || told.User != user || told.Secrets[hub][user] != secret || !told.Changed {
		t.Fatalf("%+v", told)
	}
}

func TestAStoppedSignInEndsWithoutAnAccount(t *testing.T) {
	folder := desktop(t, door(t, nil))
	done := make(chan answer)
	go func() { done <- run(request{ID: "in", Folder: folder, Args: []string{"auth", "login"}}) }()
	shown(t, "in", "R6TB-2WQX")
	desk.stop("in")
	if told := <-done; told.Code != 2 || told.Changed {
		t.Fatalf("%+v", told)
	}
}

func TestTwoCommandsWithoutANameBothFinish(t *testing.T) {
	arrived, open := make(chan struct{}, 2), make(chan struct{})
	folder := desktop(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		arrived <- struct{}{}
		<-open
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprint(w, `{"login":"q7xk2mvp"}`)
	}))
	done := make(chan answer)
	for range 2 {
		go func() {
			done <- run(request{Folder: folder, Args: []string{"api", "user", "--jq", ".login"}, User: user, Secrets: signed()})
		}()
	}
	<-arrived
	<-arrived
	close(open)
	for range 2 {
		if told := <-done; told.Code != 0 || told.Output != user+"\n" {
			t.Fatalf("%+v", told)
		}
	}
}

func TestSwitchingTheAccountHandsBackTheOneInUse(t *testing.T) {
	var seen []string
	folder := desktop(t, answers(t, &seen, `{}`))
	ask := request{ID: "a", Folder: folder, Args: []string{"auth", "switch", "--user", "vp9d2x"}, User: user, Secrets: secrets{hub: {user: secret, "vp9d2x": "d7uc7h"}}}
	told := run(ask)
	if told.Code != 0 || told.User != "vp9d2x" || !told.Changed || len(told.Secrets[hub]) != 2 {
		t.Fatalf("%+v", told)
	}
	ask.Args, ask.User = []string{"auth", "token"}, told.User
	if told := run(ask); told.Output != "d7uc7h\n" || told.Changed {
		t.Fatalf("%+v", told)
	}
	ask.User = user
	if told := run(ask); told.Output != secret+"\n" || told.User != user || told.Changed {
		t.Fatalf("%+v", told)
	}
}
