package main

import (
	"bytes"
	"compress/gzip"
	"net/http"
	"strconv"
	"strings"
	"sync"
)

// The build embeds immutable scripts and styles. Keep one negotiated representation per resource.
var compressedAssets sync.Map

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
		w.Header().Set("Content-Encoding", "gzip")
		if hit, ok := compressedAssets.Load(key); ok {
			return hit.([]byte)
		}
		var b bytes.Buffer
		z, _ := gzip.NewWriterLevel(&b, gzip.BestCompression)
		z.Write(data)
		z.Close()
		result, _ := compressedAssets.LoadOrStore(key, b.Bytes())
		return result.([]byte)
	}
	return data
}
