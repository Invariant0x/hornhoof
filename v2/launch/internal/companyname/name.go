// Package companyname defines the display-name contract shared by first launch and the installer.
package companyname

import (
	"strings"
	"unicode"
	"unicode/utf8"
)

func Valid(name string) bool {
	return utf8.ValidString(name) && strings.TrimSpace(name) != "" && utf8.RuneCountInString(name) <= 80 && strings.IndexFunc(name, unicode.IsControl) < 0
}
