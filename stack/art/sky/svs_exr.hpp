#pragma once

// Read only the NASA SVS 4851 galactic plates: RGB HALF scan lines, ZIP-16.
// The official EXRs are pinned by SHA-256 in stellar.sh. A block at a time
// preserves the native linear flux without a full-size raster on disk or in RAM.
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <fstream>
#include <stdexcept>
#include <string>
#include <vector>
#include <zlib.h>

namespace svs {
using Bytes = std::vector<unsigned char>;
static_assert(std::endian::native == std::endian::little);

inline void require(bool valid) {
    if (!valid) throw std::runtime_error("Expected a complete, unmodified NASA SVS 4851 ZIP RGB HALF plate");
}

template <class T> T scalar(std::istream &input) {
    T value;
    require(bool(input.read(reinterpret_cast<char *>(&value), sizeof value)));
    return value;
}

inline std::string field(std::istream &input) {
    std::string key;
    for (;;) {
        char c = scalar<char>(input);
        if (!c) return key;
        require(key.size() < 255);
        key += c;
    }
}

inline void header(std::istream &input, int width) {
    require(scalar<uint32_t>(input) == 20000630 && scalar<uint32_t>(input) == 2);
    bool rgb = false, zip = false, dimensions = false;
    for (;;) {
        const auto name = field(input);
        if (name.empty()) break;
        const auto type = field(input);
        const auto size = scalar<uint32_t>(input);
        if (name == "channels") {
            require(type == "chlist" && size == 55);
            for (auto channel : {"B", "G", "R"}) {
                require(field(input) == channel && scalar<uint32_t>(input) == 1);
                input.ignore(4);
                require(scalar<uint32_t>(input) == 1 && scalar<uint32_t>(input) == 1);
            }
            require(scalar<char>(input) == 0);
            rgb = true;
        } else if (name == "compression") {
            require(size == 1 && scalar<char>(input) == 3);
            zip = true;
        } else if (name == "dataWindow") {
            require(size == 16 && scalar<int>(input) == 0 && scalar<int>(input) == 0);
            require(scalar<int>(input) == width - 1 && scalar<int>(input) == width / 2 - 1);
            dimensions = true;
        } else {
            require(size < 65536);
            input.ignore(size);
        }
    }
    require(rgb && zip && dimensions);
}

inline void unpack(const Bytes &compressed, size_t count, Bytes &predictor, Bytes &pixels) {
    uLongf size = pixels.size();
    require(uncompress(predictor.data(), &size, compressed.data(), count) == Z_OK && size == pixels.size());
    // Undo the byte predictor, then interleave low and high bytes of each sample.
    for (size_t i = 1; i < size; ++i)
        predictor[i] = static_cast<unsigned char>(predictor[i - 1] + predictor[i] - 128);
    for (size_t i = 0; i < size / 2; ++i) {
        pixels[2 * i] = predictor[i];
        pixels[2 * i + 1] = predictor[size / 2 + i];
    }
}

template <class Scanline> void read(const std::string &path, int width, Scanline consume) {
    std::ifstream input(path, std::ios::binary);
    if (!input) throw std::runtime_error("Cannot read " + path);
    header(input, width);
    std::vector<uint64_t> offsets(width / 32);
    for (auto &offset : offsets) offset = scalar<uint64_t>(input);
    Bytes raw(width * 6 * 16), compressed(raw.size()), predictor(raw.size());
    std::vector<float> row(width * 3);
    std::array<float, 0x7c00> half;
    for (int i = 0; i < int(half.size()); ++i) {
        const int exponent = i >> 10;
        half[i] = std::ldexp(float((exponent ? 1024 : 0) + (i & 1023)), exponent ? exponent - 25 : -24);
    }
    int y = 0;
    for (const auto offset : offsets) {
        input.seekg(offset);
        require(scalar<int>(input) == y);
        const auto n = scalar<uint32_t>(input);
        require(n > 0 && n <= raw.size());
        auto &block = n == raw.size() ? raw : compressed;
        require(bool(input.read(reinterpret_cast<char *>(block.data()), n)));
        if (n < raw.size()) unpack(compressed, n, predictor, raw);
        for (int line = 0; line < 16; ++line) {
            const auto bytes = raw.data() + line * width * 6;
            for (int i = 0; i < width * 3; ++i) {
                const int bits = bytes[2 * i] + (bytes[2 * i + 1] << 8);
                require(bits < int(half.size()));
                row[i] = half[bits];
            }
            consume(y++, row.data() + 2 * width, row.data() + width, row.data());
        }
    }
}
} // namespace svs
