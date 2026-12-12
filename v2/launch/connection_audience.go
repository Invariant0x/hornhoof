package main

import "slices"

type connectionAudience struct {
	Mode        string   `json:"mode"`
	Departments []string `json:"departments,omitempty"`
}

type connectionGrant struct {
	Audience connectionAudience
	Receipt  string
}

func (a connectionAudience) valid(d directory) bool {
	switch a.Mode {
	case "owner", "company":
		return len(a.Departments) == 0
	case "departments":
		if len(a.Departments) == 0 {
			return false
		}
		for i, id := range a.Departments {
			if !d.hasDepartment(id) {
				return false
			}
			if slices.Contains(a.Departments[:i], id) {
				return false
			}
		}
		return true
	default:
		return false
	}
}

func (a connectionAudience) allows(p person) bool {
	if p.ID == "" {
		return false
	}
	switch a.Mode {
	case "owner":
		return p.Owner
	case "company":
		return len(a.Departments) == 0
	case "departments":
		return p.Owner || slices.Contains(a.Departments, p.Department)
	default:
		return false
	}
}
