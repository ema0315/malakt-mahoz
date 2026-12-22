package main

import "C"

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"os"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/cli/cli/v2/api"
	"github.com/cli/cli/v2/internal/config"
	"github.com/cli/cli/v2/internal/gh"
	"github.com/cli/cli/v2/internal/keyring"
	"github.com/cli/cli/v2/internal/telemetry"
	"github.com/cli/cli/v2/pkg/cmd/factory"
	"github.com/cli/cli/v2/pkg/cmd/root"
	"github.com/cli/cli/v2/pkg/cmdutil"
	"github.com/cli/cli/v2/pkg/iostreams"
	ghconfig "github.com/cli/go-gh/v2/pkg/config"
	"github.com/spf13/cobra"
)

const version = "2.108.0"
const hub = "github.com"
const refresh = "\x1b[J"

type secrets map[string]map[string]string

type request struct {
	ID      string   `json:"id"`
	Args    []string `json:"args"`
	Input   string   `json:"input"`
	Folder  string   `json:"folder"`
	Columns int      `json:"columns"`
	User    string   `json:"user"`
	Secrets secrets  `json:"secrets"`
}

type answer struct {
	Code    int      `json:"code"`
	Output  string   `json:"output"`
	Links   []string `json:"links"`
	User    string   `json:"user"`
	Secrets secrets  `json:"secrets"`
	Changed bool     `json:"changed"`
}

type stream struct {
	sync.Mutex
	bytes.Buffer
}

func (s *stream) Write(p []byte) (int, error) {
	s.Lock()
	defer s.Unlock()
	return s.Buffer.Write(p)
}

func (s *stream) Fd() uintptr { return ^uintptr(0) }

func (s *stream) text() string {
	s.Lock()
	defer s.Unlock()
	all := s.Buffer.String()
	if at := strings.LastIndex(all, refresh); at >= 0 {
		return all[at+len(refresh):]
	}
	return all
}

type source struct{ io.Reader }

func (source) Close() error { return nil }
func (source) Fd() uintptr  { return ^uintptr(0) }

type opener struct{ links *[]string }

func (o opener) Browse(link string) error {
	*o.links = append(*o.links, link)
	return nil
}

type running struct {
	id   string
	out  *stream
	stop context.CancelFunc
}

type table struct {
	sync.Mutex
	idle   *sync.Cond
	folder string
	live   []*running
}

var desk = func() *table {
	t := &table{}
	t.idle = sync.NewCond(t)
	return t
}()

func (t *table) sit(ask request) (*running, context.Context) {
	t.Lock()
	defer t.Unlock()
	for len(t.live) > 0 && t.folder != ask.Folder {
		t.idle.Wait()
	}
	if t.folder != ask.Folder {
		keyring.MockInit()
	}
	t.folder = ask.Folder
	ctx, stop := context.WithCancel(context.Background())
	now := &running{ask.ID, &stream{}, stop}
	t.live = append(t.live, now)
	return now, ctx
}

func (t *table) leave(done *running) {
	t.Lock()
	defer t.Unlock()
	done.stop()
	t.live = slices.DeleteFunc(t.live, func(now *running) bool { return now == done })
	t.idle.Broadcast()
}

func (t *table) said(id string) string {
	t.Lock()
	defer t.Unlock()
	for _, now := range t.live {
		if now.id == id {
			return now.out.text()
		}
	}
	return ""
}

func (t *table) stop(id string) {
	t.Lock()
	defer t.Unlock()
	for _, now := range t.live {
		if now.id == id {
			now.stop()
		}
	}
}

func drawer(host string) string { return "gh:" + host }

func account(auth gh.AuthConfig, given secrets, chosen string) error {
	for _, host := range auth.Hosts() {
		for _, user := range auth.UsersForHost(host) {
			if given[host][user] == "" {
				if err := auth.Logout(host, user); err != nil {
					return err
				}
			}
		}
	}
	for host, users := range given {
		active, _ := auth.ActiveUser(host)
		known := auth.UsersForHost(host)
		for user, secret := range users {
			if err := keyring.Set(drawer(host), user, secret); err != nil {
				return err
			}
			if user == active {
				if err := keyring.Set(drawer(host), "", secret); err != nil {
					return err
				}
			}
			if !slices.Contains(known, user) {
				if _, err := auth.Login(host, user, secret, "https", true); err != nil {
					return err
				}
			}
		}
	}
	if active, _ := auth.ActiveUser(hub); active != chosen && given[hub][chosen] != "" {
		return auth.SwitchUser(hub, chosen)
	}
	return nil
}

func accounts(auth gh.AuthConfig) secrets {
	all := secrets{}
	for _, host := range auth.Hosts() {
		for _, user := range auth.UsersForHost(host) {
			if secret, err := keyring.Get(drawer(host), user); err == nil {
				if all[host] == nil {
					all[host] = map[string]string{}
				}
				all[host][user] = secret
			}
		}
	}
	return all
}

func prepare(ask request) (gh.Config, *iostreams.IOStreams, error) {
	desk.Lock()
	defer desk.Unlock()
	columns, plain := "", "1"
	if ask.Columns > 0 {
		columns, plain = strconv.Itoa(ask.Columns), ""
	}
	for name, value := range map[string]string{
		"HOME": ask.Folder, "TMPDIR": ask.Folder, "GH_CONFIG_DIR": ask.Folder,
		"XDG_CACHE_HOME": ask.Folder, "XDG_STATE_HOME": ask.Folder, "XDG_DATA_HOME": ask.Folder,
		"GH_FORCE_TTY": columns, "GH_PROMPT_DISABLED": "1", "GH_SPINNER_DISABLED": "1",
		"GH_NO_UPDATE_NOTIFIER": "1", "GH_TELEMETRY": "disabled", "NO_COLOR": plain, "TERM": "xterm-256color", "GLAMOUR_STYLE": "dark", "PAGER": "", "GH_PAGER": "",
	} {
		if err := os.Setenv(name, value); err != nil {
			return nil, nil, err
		}
	}
	if err := ghconfig.Reload(nil); err != nil {
		return nil, nil, err
	}
	cfg, err := config.NewConfig()
	if err != nil {
		return nil, nil, err
	}
	cfg.Set("", "expiring_credentials", "disabled")
	return cfg, iostreams.System(), account(cfg.Authentication(), ask.Secrets, ask.User)
}

func spoken(args []string) []string {
	if len(args) < 2 || args[0] != "auth" {
		return args
	}
	has := func(names ...string) bool {
		return slices.ContainsFunc(args, func(arg string) bool {
			name, _, _ := strings.Cut(arg, "=")
			return slices.Contains(names, name)
		})
	}
	switch {
	case has("--help"):
	case args[1] == "login" && !has("--web", "-w", "--with-token"):
		return append(slices.Clone(args), "--web")
	case args[1] == "refresh" && !has("--hostname", "-h"):
		return append(slices.Clone(args), "--hostname", hub)
	}
	return args
}

func complain(out io.Writer, cmd *cobra.Command, err error) int {
	var auth *root.AuthError
	var none cmdutil.NoResultsError
	var flag *cmdutil.FlagError
	var status api.HTTPError
	switch {
	case errors.Is(err, cmdutil.SilentError):
		return 1
	case errors.Is(err, cmdutil.PendingError):
		return 8
	case cmdutil.IsUserCancellation(err), errors.Is(err, context.Canceled):
		return 2
	case errors.As(err, &auth):
		return 4
	case errors.As(err, &none):
		fmt.Fprintln(out, none.Error())
		return 0
	}
	fmt.Fprintln(out, err)
	if errors.As(err, &flag) || strings.HasPrefix(err.Error(), "unknown command ") {
		fmt.Fprintf(out, "\n%s\n", cmd.UsageString())
	}
	if errors.As(err, &status) && status.StatusCode != 401 {
		if advice := status.ScopesSuggestion(); advice != "" {
			fmt.Fprintln(out, advice)
		}
	}
	return 1
}

func work(ask request, out *stream, ctx context.Context) answer {
	told := answer{Links: []string{}, Secrets: ask.Secrets}
	fail := func(err error) answer {
		fmt.Fprintln(out, err)
		told.Code = 1
		told.Output = out.text()
		return told
	}
	cfg, streams, err := prepare(ask)
	if err != nil {
		return fail(err)
	}
	streams.In = source{strings.NewReader(ask.Input)}
	streams.Out, streams.ErrOut = out, out
	streams.SetContentSanitization(true)
	streams.SetStdinTTY(false)
	streams.SetStdoutTTY(ask.Columns > 0)
	streams.SetStderrTTY(ask.Columns > 0)
	streams.SetAlternateScreenBufferEnabled(false)
	streams.SetNeverPrompt(true)
	streams.SetSpinnerDisabled(true)
	streams.SetPager("")
	quiet := &telemetry.NoOpService{}
	made := factory.New(version, "", func() (gh.Config, error) { return cfg, nil }, streams, "gh", quiet)
	made.Browser = opener{&told.Links}
	top, err := root.NewCmdRoot(made, quiet, version, "")
	if err != nil {
		return fail(err)
	}
	top.SetArgs(spoken(ask.Args))
	top.SetOut(out)
	top.SetErr(out)
	before, _ := cfg.Authentication().ActiveUser(hub)
	if cmd, err := top.ExecuteContextC(ctx); err != nil {
		told.Code = complain(out, cmd, err)
	}
	auth := cfg.Authentication()
	told.User, _ = auth.ActiveUser(hub)
	told.Secrets = accounts(auth)
	told.Changed = told.User != before || !maps.EqualFunc(told.Secrets, ask.Secrets, maps.Equal[map[string]string])
	told.Output = out.text()
	return told
}

func run(ask request) answer {
	now, ctx := desk.sit(ask)
	defer desk.leave(now)
	done := make(chan answer, 1)
	go func() { done <- work(ask, now.out, ctx) }()
	select {
	case told := <-done:
		return told
	case <-ctx.Done():
	}
	select {
	case told := <-done:
		return told
	case <-time.After(time.Second):
		return answer{Code: 2, Output: now.out.text(), Links: []string{}, Secrets: ask.Secrets}
	}
}

func reply(told answer) *C.char {
	text, _ := json.Marshal(told)
	return C.CString(string(text))
}

//export malakt_gh
func malakt_gh(text *C.char) *C.char {
	var ask request
	if err := json.Unmarshal([]byte(C.GoString(text)), &ask); err != nil {
		return reply(answer{Code: 1, Output: err.Error()})
	}
	return reply(run(ask))
}

//export malakt_gh_output
func malakt_gh_output(id *C.char) *C.char { return C.CString(desk.said(C.GoString(id))) }

//export malakt_gh_stop
func malakt_gh_stop(id *C.char) { desk.stop(C.GoString(id)) }

func main() {}
