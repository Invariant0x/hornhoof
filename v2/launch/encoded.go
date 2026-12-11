package main

import (
	"bytes"
	"compress/gzip"
	"net/http"
	"strconv"
	"strings"
)

var compressedPage = func() []byte {
	var b bytes.Buffer
	z := gzip.NewWriter(&b)
	z.Write([]byte(page))
	z.Close()
	return b.Bytes()
}()

func negotiateText(w http.ResponseWriter, r *http.Request, key string, data []byte) []byte {
	w.Header().Add("Vary", "Accept-Encoding")
	for _, offer := range strings.Split(r.Header.Get("Accept-Encoding"), ",") {
		encoding, quality, _ := strings.Cut(strings.TrimSpace(offer), ";")
		if !strings.EqualFold(strings.TrimSpace(encoding), "gzip") {
			continue
		}
		if quality != "" {
			n, err := strconv.ParseFloat(strings.TrimPrefix(strings.TrimSpace(quality), "q="), 64)
			if err != nil || n <= 0 {
				return data
			}
		}
		var encoded []byte
		if key == "/" {
			encoded = compressedPage
		} else {
			encoded, _ = assets.ReadFile(strings.TrimPrefix(key, "/") + ".gz")
		}
		if len(encoded) > 0 {
			w.Header().Set("Content-Encoding", "gzip")
			return encoded
		}
		return data
	}
	return data
}
