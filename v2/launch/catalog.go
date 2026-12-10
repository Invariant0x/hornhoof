package main

import (
	"embed"
	"encoding/json"
	"io/fs"
	"path"
	"sort"
	"strings"
)

//go:embed ui worlds/*/world.json worlds/*/art
var assets embed.FS

type worldPack struct {
	ID     string            `json:"id"`
	Order  int               `json:"order"`
	Name   map[string]string `json:"name"`
	Detail map[string]string `json:"detail"`
	Warm   []string          `json:"warm,omitempty"`
}

func readCatalog() ([]byte, string) {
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
	return data, strings.NewReplacer("{{DEFAULT_WORLD}}", packs[0].ID, "{{THEMES}}", styles.String(), "{{CATALOG}}", string(data)).Replace(string(doc))
}
