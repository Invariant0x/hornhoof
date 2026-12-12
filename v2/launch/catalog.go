package main

import (
	"cmp"
	"embed"
	"encoding/json"
	"fmt"
	"html/template"
	"io/fs"
	"os"
	"path"
	"sort"
	"strings"
)

//go:embed ui worlds/*/world.json worlds/*/art
var assets embed.FS

func embeddedFile(name string) []byte {
	data, err := assets.ReadFile(name)
	if err != nil {
		panic(err)
	}
	return data
}

func readEmbeddedJSON(name string, target any) {
	if err := json.Unmarshal(embeddedFile(name), target); err != nil {
		panic(fmt.Errorf("%s: %w", name, err))
	}
}

// json.Marshal escapes markup in localized names before embedding them in a script element.
func scriptJSON(value any) template.JS {
	data, err := json.Marshal(value)
	if err != nil {
		panic(err)
	}
	return template.JS(data)
}

var entryLinks = func() []string {
	var files []string
	readEmbeddedJSON("ui/runtime/entry.json", &files)
	links := make([]string, 0, len(files))
	for _, file := range files {
		links = append(links, "</ui/runtime/"+file+">; rel=modulepreload")
	}
	return links
}()

type templateStart struct {
	Art       map[string]string `json:"art"`
	Buildings []string          `json:"buildings"`
}
type starter struct {
	Buildings []string          `json:"buildings,omitempty"`
	ID        string            `json:"id"`
	Name      map[string]string `json:"name"`
	Detail    map[string]string `json:"detail"`
	Art       map[string]string `json:"art"`
}

type worldPack struct {
	Surface       string                   `json:"surface,omitempty"`
	Availability  string                   `json:"availability,omitempty"`
	Opening       map[string]string        `json:"opening,omitempty"`
	Engine        bool                     `json:"engine,omitempty"`
	TemplateGuide map[string]string        `json:"templateGuide,omitempty"`
	Starts        map[string]templateStart `json:"starts"`
	Scenarios     []starter                `json:"scenarios"`
	ID            string                   `json:"id"`
	Order         int                      `json:"order"`
	Name          map[string]string        `json:"name"`
	Detail        map[string]string        `json:"detail"`
	Warm          []string                 `json:"warm,omitempty"`
	AgentNames    map[string][]string      `json:"agentNames,omitempty"`
}

type wizardLocale struct{ ID, Name, Dir string }

func readCatalog() ([]worldPack, string) {
	paths, err := fs.Glob(assets, "worlds/*/world.json")
	if err != nil || len(paths) == 0 {
		panic("Missing world catalog")
	}
	packs := make([]worldPack, 0, len(paths))
	var styles strings.Builder
	for _, file := range paths {
		var pack worldPack
		readEmbeddedJSON(file, &pack)
		pack.ID = path.Base(path.Dir(file))
		if pack.Availability == "soon" {
			packs = append(packs, pack)
			continue
		}
		if pack.Availability == "preview" && os.Getenv("HORNHOOF_PREVIEW_WORLD") == pack.ID {
			pack.Availability = ""
		}
		dir := path.Dir(file) + "/art/"
		readEmbeddedJSON(dir+"templates.json", &pack.Starts)
		styles.Write(embeddedFile(dir + "look.css"))
		readEmbeddedJSON(dir+"warm.json", &pack.Warm)
		packs = append(packs, pack)
	}
	sort.SliceStable(packs, func(i, j int) bool { return packs[i].Order < packs[j].Order })
	var locales []wizardLocale
	readEmbeddedJSON("ui/locales.json", &locales)
	var html strings.Builder
	view := template.Must(template.New("picker").Parse(string(embeddedFile("ui/index.html"))))
	err = view.Execute(&html, struct {
		Locales                         []wizardLocale
		DefaultWorld, Version           string
		Packs                           []worldPack
		Catalog, Templates, Preferences template.JS
		Themes, Layout                  template.CSS
	}{
		Locales: locales, DefaultWorld: packs[0].ID, Version: cmp.Or(os.Getenv("HORNHOOF_VERSION"), string(embeddedFile("ui/version.txt"))), Packs: packs,
		Catalog: scriptJSON(packs), Templates: scriptJSON(json.RawMessage(embeddedFile("ui/company-templates.json"))),
		Preferences: template.JS(embeddedFile("ui/preferences.js")), Themes: template.CSS(styles.String()),
		Layout: template.CSS(string(embeddedFile("ui/picker.css")) + "\n" + string(embeddedFile("ui/version-mark.css"))),
	})
	if err != nil {
		panic(err)
	}
	return packs, html.String()
}
