package main

import (
	"embed"
	"encoding/json"
	"html/template"
	"io/fs"
	"path"
	"sort"
	"strings"
)

//go:embed ui worlds/*/world.json worlds/*/art
var assets embed.FS

type starter struct {
	ID     string            `json:"id"`
	Name   map[string]string `json:"name"`
	Detail map[string]string `json:"detail"`
	Art    map[string]string `json:"art"`
}

type worldPack struct {
	Setup     map[string]map[string]string `json:"setup"`
	Scenarios []starter                    `json:"scenarios"`
	ID        string                       `json:"id"`
	Order     int                          `json:"order"`
	Name      map[string]string            `json:"name"`
	Detail    map[string]string            `json:"detail"`
	Warm      []string                     `json:"warm,omitempty"`
}

func readCatalog() ([]worldPack, []byte, string) {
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
		dir := path.Dir(file)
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
	var html strings.Builder
	view := template.Must(template.New("picker").Parse(string(doc)))
	// Scripts and CSS come from the embedded build. json.Marshal escapes HTML in catalog strings.
	err = view.Execute(&html, struct {
		DefaultWorld         string
		Packs                []worldPack
		Catalog, Preferences template.JS
		Themes, Layout       template.CSS
	}{packs[0].ID, packs, template.JS(data), template.JS(prefs), template.CSS(styles.String()), template.CSS(layout)})
	if err != nil {
		panic(err)
	}
	return packs, data, html.String()
}
