package main

import "testing"

func TestStarterArtworkAndLabels(t *testing.T) {
	for _, pack := range packs {
		if pack.Availability == "soon" {
			continue
		}
		ids := make(map[string]bool)
		if len(pack.Scenarios) == 0 {
			t.Errorf("%s has no starting scene", pack.ID)
		}
		for _, scene := range pack.Scenarios {
			if scene.ID == "" || ids[scene.ID] {
				t.Errorf("invalid scenario ID %q in %s", scene.ID, pack.ID)
			}
			ids[scene.ID] = true
			for language := range pack.Name {
				if scene.Name[language] == "" || scene.Detail[language] == "" {
					t.Errorf("%s/%s missing %s labels", pack.ID, scene.ID, language)
				}
				art := scene.Art[language]
				if art == "" {
					art = scene.Art["en"]
				}
				if _, err := assets.ReadFile("worlds/" + pack.ID + "/art/" + art); err != nil {
					t.Error(err)
				}
			}
		}
	}
}

func TestEachTemplateHasItsOwnPreviewAndStart(t *testing.T) {
	var templates []struct{ Key string }
	readEmbeddedJSON("ui/company-templates.json", &templates)
	for _, pack := range packs {
		if pack.Availability == "soon" {
			continue
		}
		seen := map[string]bool{}
		for _, template := range templates {
			start, ok := pack.Starts[template.Key]
			if !ok || (len(start.Buildings) == 0) != (template.Key == "") {
				t.Errorf("%s/%s: inconsistent starting composition", pack.ID, template.Key)
			}
			if seen[start.Art["en"]] {
				t.Errorf("repeated template illustration in %s: %s", pack.ID, start.Art["en"])
			}
			seen[start.Art["en"]] = true
			for lang := range pack.Name {
				file := start.Art[lang]
				if file == "" {
					file = start.Art["en"]
				}
				for _, prefix := range []string{"", "small-"} {
					if _, err := assets.ReadFile("worlds/" + pack.ID + "/art/" + prefix + file); err != nil {
						t.Error(err)
					}
				}
			}
		}
	}
}
