// Package plan defines the local contract for a machine's personal subscriptions.
package plan

import (
	"crypto/hmac"
	"crypto/sha256"
	_ "embed"
	"encoding/hex"
	"encoding/json"
)

const EnvelopeVersion = 1

// One version byte, a 96-bit nonce and a 128-bit authentication tag.
const EnvelopeSize = 29
const MaxProfile int64 = 4 << 20

type Provider struct {
	ID     string `json:"id"`
	Name   string `json:"name"`
	Method string `json:"method"`
	Custom bool   `json:"custom,omitempty"`
}

//go:embed providers.json
var catalogue []byte

const (
	DeviceLogin  = "device"
	ConsoleLogin = "console"
	ModelLogin   = "model"
)

const LocalModel = "local_model"
const CustomAPI = "custom_api"

var Providers []Provider

func init() {
	if err := json.Unmarshal(catalogue, &Providers); err != nil {
		panic(err)
	}
}

func ProfileFile(id string) string { return "plan-" + id + ".sealed" }

func LoginMethod(id string) string {
	for _, p := range Providers {
		if p.ID == id {
			return p.Method
		}
	}
	return ""
}
func Valid(id string) bool { return LoginMethod(id) != "" }
func Grant(secret, scope string) string {
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write([]byte(scope))
	return hex.EncodeToString(mac.Sum(nil))
}
func Instance(secret string) string { return Grant(secret, "instance")[:24] }
