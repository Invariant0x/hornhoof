package tracker

import (
	_ "embed"
	"encoding/json"
	"io"
	"strings"
)

//go:embed planning.md
var Instructions string

type Proposal struct {
	Question  string `json:"question,omitempty"`
	Criterion string `json:"criterion,omitempty"`
	Steps     []Step `json:"steps,omitempty"`
}

func ParseProposal(text string) (Proposal, error) {
	var p Proposal
	text = strings.TrimSpace(text)
	if strings.HasPrefix(text, "\x60\x60\x60json\n") && strings.HasSuffix(text, "\x60\x60\x60") {
		text = strings.TrimSuffix(strings.TrimPrefix(text, "\x60\x60\x60json\n"), "\x60\x60\x60")
	}
	dec := json.NewDecoder(strings.NewReader(text))
	dec.DisallowUnknownFields()
	if dec.Decode(&p) != nil || dec.Decode(&struct{}{}) != io.EOF {
		return Proposal{}, Invalid
	}
	switch {
	case p.Question != "":
		if !validText(p.Question, 600) || p.Criterion != "" || len(p.Steps) > 0 {
			return Proposal{}, Invalid
		}
	case p.Criterion != "":
		if !validText(p.Criterion, 600) || len(p.Steps) > 0 {
			return Proposal{}, Invalid
		}
	default:
		if len(p.Steps) < 2 || len(p.Steps) > 5 {
			return Proposal{}, Invalid
		}
		seen := map[string]bool{}
		for i, s := range p.Steps {
			next, ok := s.clean()
			key := strings.ToLower(next.Title)
			if !ok || seen[key] {
				return Proposal{}, Invalid
			}
			p.Steps[i] = next
			seen[key] = true
		}
	}
	return p, nil
}
