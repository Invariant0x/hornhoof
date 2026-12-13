package device

import (
	"fmt"
	"strings"
	"testing"
)

func TestCodexOptionsVisibilityAndErrors(t *testing.T) {
	raw := []byte(`{"models":[{"slug":"a","visibility":"list","display_name":"Alpha","supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"}],"default_reasoning_level":"medium"},{"slug":"b","visibility":"hide","display_name":"Beta"}]}`)
	models := codexOptions(raw)
	if len(models) != 1 {
		t.Fatalf("expected 1 model, got %d", len(models))
	}
	if models[0].ID != "a" || models[0].Name != "Alpha" {
		t.Fatalf("wrong id/name: %v", models[0])
	}
	if len(models[0].Efforts) != 2 || models[0].Efforts[0] != "low" || models[0].Efforts[1] != "medium" {
		t.Fatalf("wrong efforts: %v", models[0].Efforts)
	}
	if models[0].DefaultEffort != "medium" {
		t.Fatalf("wrong default: %v", models[0].DefaultEffort)
	}
	if len(codexOptions([]byte("not json"))) != 0 {
		t.Fatal("expected empty on malformed input")
	}
}

func TestCodexOptionsDuplicateLevels(t *testing.T) {
	raw := []byte(`{"models":[{"slug":"x","visibility":"list","display_name":"Ex","supported_reasoning_levels":[{"effort":"high"},{"effort":"high"},{"effort":"low"}],"default_reasoning_level":"high"}]}`)
	models := codexOptions(raw)
	if len(models) != 1 {
		t.Fatalf("expected 1 model, got %d", len(models))
	}
	if len(models[0].Efforts) != 2 {
		t.Fatalf("expected 2 unique efforts, got %v", models[0].Efforts)
	}
	if models[0].Efforts[0] != "low" || models[0].Efforts[1] != "high" {
		t.Fatalf("expected ordered low,high got %v", models[0].Efforts)
	}
}

func TestAntigravityOptionsGrouping(t *testing.T) {
	listing := "neon-high  Neon (High)\nneon-low  Neon (Low)\nneon-medium  Neon (Medium)\n"
	models := antigravityOptions(listing)
	if len(models) != 1 {
		t.Fatalf("expected 1 grouped model, got %d: %v", len(models), models)
	}
	if models[0].ID != "neon" || models[0].Name != "Neon" {
		t.Fatalf("wrong id/name: %v", models[0])
	}
	if len(models[0].Efforts) != 3 {
		t.Fatalf("expected 3 efforts, got %v", models[0].Efforts)
	}
	if models[0].Efforts[0] != "low" || models[0].Efforts[1] != "medium" || models[0].Efforts[2] != "high" {
		t.Fatalf("expected ordered low,medium,high got %v", models[0].Efforts)
	}
}

func TestAntigravityOptionsIncompatibleNames(t *testing.T) {
	listing := "x-base  X (High)\ny-low  X (Low)\n"
	models := antigravityOptions(listing)
	if len(models) != 2 {
		t.Fatalf("expected 2 separate models, got %d: %v", len(models), models)
	}
	if models[0].ID != "x-base" || models[0].Name != "X (High)" {
		t.Fatalf("first model wrong: %v", models[0])
	}
	if models[1].ID != "y-low" || models[1].Name != "X (Low)" {
		t.Fatalf("second model wrong: %v", models[1])
	}
}

func TestAntigravityOptionsSingleLevelKept(t *testing.T) {
	listing := "solo-high  Solo (High)\n"
	models := antigravityOptions(listing)
	if len(models) != 1 {
		t.Fatalf("expected 1 model, got %d", len(models))
	}
	if models[0].ID != "solo-high" || models[0].Name != "Solo (High)" {
		t.Fatalf("single level should keep original id/name: %v", models[0])
	}
}

func TestAntigravityOptionsEmptyAndMalformed(t *testing.T) {
	if len(antigravityOptions("")) != 0 {
		t.Fatal("expected empty for empty input")
	}
	if len(antigravityOptions("garbage no separator\n")) != 0 {
		t.Fatal("expected empty for malformed input")
	}
}

func TestCodexOptionsProviderListNames(t *testing.T) {
	raw := []byte(`{"models":[{"slug":"gpt-4o","visibility":"list","display_name":"GPT-4o","supported_reasoning_levels":[{"effort":"low"}],"default_reasoning_level":"low"},{"slug":"claude-3","visibility":"list","display_name":"Claude 3"}]}`)
	models := codexOptions(raw)
	if len(models) != 2 {
		t.Fatalf("expected 2 models, got %d", len(models))
	}
	if models[0].ID != "gpt-4o" || models[0].Name != "GPT-4o" {
		t.Fatalf("first model wrong: %v", models[0])
	}
	if models[1].ID != "claude-3" || models[1].Name != "Claude 3" {
		t.Fatalf("second model wrong: %v", models[1])
	}
}

func TestCodexOptionsRepeatedIdenticalEffortNotFamily(t *testing.T) {
	raw := []byte(`{"models":[{"slug":"m","visibility":"list","display_name":"M","supported_reasoning_levels":[{"effort":"high"},{"effort":"high"}],"default_reasoning_level":"high"}]}`)
	models := codexOptions(raw)
	if len(models) != 1 {
		t.Fatalf("expected 1 model, got %d", len(models))
	}
	if len(models[0].Efforts) != 1 || models[0].Efforts[0] != "high" {
		t.Fatalf("expected single high effort, got %v", models[0].Efforts)
	}
}

func TestCodexOptionsSixtyRowCap(t *testing.T) {
	var sb strings.Builder
	sb.WriteString(`{"models":[`)
	for i := 0; i < 65; i++ {
		if i > 0 {
			sb.WriteString(",")
		}
		sb.WriteString(fmt.Sprintf(`{"slug":"m%d","visibility":"list","display_name":"M%d"}`, i, i))
	}
	sb.WriteString(`]}`)
	models := codexOptions([]byte(sb.String()))
	if len(models) != 60 {
		t.Fatalf("expected 60 models, got %d", len(models))
	}
}

func TestCodexOptionsOverlongIdentifierSkipped(t *testing.T) {
	longSlug := strings.Repeat("x", 81)
	raw := []byte(fmt.Sprintf(`{"models":[{"slug":"%s","visibility":"list","display_name":"Long"}]}`, longSlug))
	models := codexOptions(raw)
	if len(models) != 0 {
		t.Fatalf("expected 0 models for overlong slug, got %d", len(models))
	}
}

func TestAntigravityOptionsSixtyRowCap(t *testing.T) {
	var sb strings.Builder
	for i := 0; i < 65; i++ {
		sb.WriteString(fmt.Sprintf("m%d  Model%d\n", i, i))
	}
	models := antigravityOptions(sb.String())
	if len(models) != 60 {
		t.Fatalf("expected 60 models, got %d", len(models))
	}
}

func TestAntigravityOptionsOverlongIdentifierSkipped(t *testing.T) {
	longID := strings.Repeat("x", 81)
	listing := longID + "  Long\n"
	models := antigravityOptions(listing)
	if len(models) != 0 {
		t.Fatalf("expected 0 models for overlong id, got %d", len(models))
	}
}

func TestAntigravityExplicitModel(t *testing.T) {
	listing := "active-ultra  Active (Ultra)\nactive-high  Active (High)\nactive-low  Active (Low)\n"
	models := antigravityOptions(listing)
	if len(models) != 2 {
		t.Fatalf("expected 2 models, got %d: %v", len(models), models)
	}
	if models[0].ID != "active-ultra" || models[0].Name != "Active (Ultra)" {
		t.Fatalf("unsupported Ultra must remain independent: %v", models[0])
	}
	if models[1].ID != "active" || models[1].Name != "Active" {
		t.Fatalf("supported levels must group: %v", models[1])
	}
	if len(models[1].Efforts) != 2 || models[1].Efforts[0] != "low" || models[1].Efforts[1] != "high" {
		t.Fatalf("expected ordered low,high got %v", models[1].Efforts)
	}
	nm := antigravityOptions("sample-none  Sample (None)\nsample-medium  Sample (Medium)\n")
	if len(nm) != 1 || strings.Join(nm[0].Efforts, ",") != "none,medium" {
		t.Fatalf("None/Medium pair wrong order: %v", nm)
	}
}
