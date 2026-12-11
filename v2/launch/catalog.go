package main

import (
	"cmp"
	"embed"
	"encoding/json"
	"html/template"
	"io/fs"
	"os"
	"path"
	"sort"
	"strings"
)

//go:embed ui worlds/*/world.json worlds/*/art
var assets embed.FS

//go:embed ui/version.txt
var builtVersion string

//go:embed ui/runtime/entry.json
var entryManifest []byte

var entryLinks = func() []string {
	var files []string
	if err := json.Unmarshal(entryManifest, &files); err != nil {
		panic(err)
	}
	links := make([]string, 0, len(files))
	for _, file := range files {
		links = append(links, "</ui/runtime/"+file+">; rel=modulepreload")
	}
	return links
}()

//go:embed ui/version-mark.css
var versionStyle string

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
}

type templateText struct {
	Name        string   `json:"name"`
	Description string   `json:"description"`
	Departments []string `json:"departments"`
}
type wizardLocale struct{ ID, Name, Dir string }
type companyTemplate struct {
	Products int                     `json:"products"`
	Key      string                  `json:"key"`
	Labels   map[string]templateText `json:"labels"`
}

func readTemplates() []companyTemplate {
	data, err := assets.ReadFile("ui/company-templates.json")
	if err != nil {
		panic(err)
	}
	var templates []companyTemplate
	if err := json.Unmarshal(data, &templates); err != nil {
		panic(err)
	}
	return templates
}

var companyTemplates = readTemplates()

func readCatalog() ([]worldPack, string) {
	paths, err := fs.Glob(assets, "worlds/*/world.json")
	if err != nil || len(paths) == 0 {
		panic("Missing world catalog")
	}
	packs := make([]worldPack, 0, len(paths))
	var styles strings.Builder
	for _, file := range paths {
		data, err := assets.ReadFile(file)
		if err != nil {
			panic(err)
		}
		var pack worldPack
		if err = json.Unmarshal(data, &pack); err != nil {
			panic(err)
		}
		pack.ID = path.Base(path.Dir(file))
		if pack.Availability == "soon" {
			packs = append(packs, pack)
			continue
		}
		if pack.Availability == "preview" && os.Getenv("HORNHOOF_PREVIEW_WORLD") == pack.ID {
			pack.Availability = ""
		}
		dir := path.Dir(file)
		starts, err := assets.ReadFile(dir + "/art/templates.json")
		if err != nil {
			panic(err)
		}
		if err = json.Unmarshal(starts, &pack.Starts); err != nil {
			panic(err)
		}
		css, err := assets.ReadFile(dir + "/art/look.css")
		if err != nil {
			panic(err)
		}
		styles.Write(css)
		warm, err := assets.ReadFile(dir + "/art/warm.json")
		if err != nil {
			panic(err)
		}
		if err = json.Unmarshal(warm, &pack.Warm); err != nil {
			panic(err)
		}
		packs = append(packs, pack)
	}
	sort.SliceStable(packs, func(i, j int) bool { return packs[i].Order < packs[j].Order })
	data, err := json.Marshal(packs)
	if err != nil {
		panic(err)
	}
	templateData, err := json.Marshal(companyTemplates)
	if err != nil {
		panic(err)
	}
	doc, err := assets.ReadFile("ui/index.html")
	if err != nil {
		panic(err)
	}
	layout, err := assets.ReadFile("ui/picker.css")
	if err != nil {
		panic(err)
	}
	prefs, err := assets.ReadFile("ui/preferences.js")
	if err != nil {
		panic(err)
	}
	var locales []wizardLocale
	localeData, err := assets.ReadFile("ui/locales.json")
	if err != nil {
		panic(err)
	}
	if err = json.Unmarshal(localeData, &locales); err != nil {
		panic(err)
	}
	var html strings.Builder
	view := template.Must(template.New("picker").Parse(string(doc)))
	// Scripts and CSS come from the embedded build. json.Marshal escapes HTML in catalog strings.
	err = view.Execute(&html, struct {
		Locales                         []wizardLocale
		DefaultWorld, Version           string
		Packs                           []worldPack
		Catalog, Templates, Preferences template.JS
		Themes, Layout                  template.CSS
	}{locales, packs[0].ID, cmp.Or(os.Getenv("HORNHOOF_VERSION"), builtVersion), packs, template.JS(data), template.JS(templateData), template.JS(prefs), template.CSS(styles.String()), template.CSS(string(layout) + "\n" + versionStyle)})
	if err != nil {
		panic(err)
	}
	return packs, html.String()
}
