#!/bin/sh
# Bake the sky offline after the first verified download of the two SVS plates.
set -eu

if [ "$#" -ne 2 ]; then
    echo "Usage: $0 CACHE_DIRECTORY OUTPUT.jpg" >&2
    exit 2
fi

mkdir -p "$1/review"
cache=$(cd "$1" && pwd -P)
source_dir=$(cd "$(dirname "$0")" && pwd -P)
origin=https://assets.science.nasa.gov/content/dam/science/cds/svs/a000000/a004800/a004851
background=milkyway_2020_8k_gal.exr
foreground=hiptyc_2020_16k_gal.exr
scratch=$(mktemp "$cache/bake.XXXXXXXX")
trap 'rm -f "$scratch"' EXIT

fetch_plate() {
    path="$cache/$1"
    if [ -f "$path" ]; then
        input="$path"
    else
        input="$scratch"
        curl --fail --location --silent --show-error --proto '=https' \
             --max-filesize 126000000 --output "$input" "$origin/$1"
    fi
    if [ "$(shasum -a 256 < "$input" | cut -d ' ' -f 1)" != "$2" ]; then
        echo "Unexpected SHA-256 for $1. Check the source and cache in $cache." >&2
        exit 1
    fi
    if [ "$input" != "$path" ]; then
        mv "$input" "$path"
    fi
}

fetch_plate "$background" d319113f35e45f7f66f2844f088639cc07cda74a5049299a6098d41e2ade3d28
fetch_plate "$foreground" bfe0caf12771680f8cbf07e000164cdac25086c2be1be5510c328b1e1b1cf9a5

jpeg_include=$(pkg-config --variable=includedir libjpeg)
jpeg_lib=$(pkg-config --variable=libdir libjpeg)
clang++ -std=c++20 -O3 -Wall -Wextra -Wpedantic "$source_dir/stellar.cpp" \
        -I"$jpeg_include" -L"$jpeg_lib" -ljpeg -lz -o "$cache/stellar"
"$cache/stellar" "$cache/$background" "$cache/$foreground" "$scratch"
"$cache/stellar" --review "$scratch" "$cache/review/test"
if [ "$(wc -c < "$scratch")" -gt 5000000 ]; then
    echo "Panorama exceeds 5 MB" >&2
    exit 1
fi
chmod 644 "$scratch"
mv "$scratch" "$2"
shasum -a 256 "$2"
printf 'Review images in %s/review\n' "$cache"
