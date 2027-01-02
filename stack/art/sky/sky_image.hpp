#pragma once

// Shared linear RGB sampling and sRGB JPEG output for both sky recipes.
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>
#include <jpeglib.h>

namespace panorama {
using std::abs;
using std::clamp;
using std::max;
using std::string;
using std::vector;
using Byte = unsigned char;
constexpr float pi = 3.14159265358979323846f;
struct V {
    float x, y, z;
    V operator+(V b) const { return {x + b.x, y + b.y, z + b.z}; }
    V operator-(V b) const { return {x - b.x, y - b.y, z - b.z}; }
    V operator*(V b) const { return {x * b.x, y * b.y, z * b.z}; }
    V operator*(float f) const { return {x * f, y * f, z * f}; }
    float dot(V b) const { return x * b.x + y * b.y + z * b.z; }
    V normal() const { return *this * (1.f / sqrtf(dot(*this))); }
};
inline float mix(float a, float b, float k) {
    return a + (b - a) * k;
}
inline V mix(V a, V b, float k) {
    return a + (b - a) * k;
}
inline V direction(float lon, float lat) {
    float s = cosf(lat);
    return {s * sinf(lon), sinf(lat), s * cosf(lon)};
}
struct Random {
    unsigned seed;
    unsigned next() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        return seed;
    }
    float u() { return (next() >> 8) * (1.f / 16777216.f); }
    float g() { return (u() + u() + u() + u() + u() + u() - 3.f) * 1.4142f; }
    V uniform() {
        float l = 2 * pi * u(), y = u() * 2 - 1, h = sqrtf(max(0.f, 1 - y * y));
        return {sinf(l) * h, y, cosf(l) * h};
    }
};
inline Byte encode(float value, float jitter) {
    float x = clamp(value, 0.f, 1.f);
    float c = x < .0031308f ? 12.92f * x : 1.055f * powf(x, 1 / 2.4f) - .055f;
    return (Byte)clamp(255 * c + jitter + .5f, 0.f, 255.f);
}
template<class Pixel>
void writeJpeg(const string &path, int width, int height, int quality, Pixel pixelAt, const string &credit = {}) {
    auto file = fopen(path.c_str(), "wb");
    if (!file) {
        perror(path.c_str());
        exit(1);
    }
    jpeg_compress_struct c;
    jpeg_error_mgr err;
    c.err = jpeg_std_error(&err);
    jpeg_create_compress(&c);
    jpeg_stdio_dest(&c, file);
    c.image_width = width;
    c.image_height = height;
    c.input_components = 3;
    c.in_color_space = JCS_RGB;
    jpeg_set_defaults(&c);
    for (int i = 0; i < 3; i++) {
        c.comp_info[i].h_samp_factor = 1;
        c.comp_info[i].v_samp_factor = 1;
    }
    c.optimize_coding = true;
    jpeg_set_quality(&c, quality, true);
    jpeg_start_compress(&c, true);
    if (!credit.empty()) {
        jpeg_write_marker(&c, JPEG_COM, reinterpret_cast<const JOCTET *>(credit.data()), credit.size());
    }
    vector<Byte> row(width * 3);
    Random rng{89187321};
    while (c.next_scanline < c.image_height) {
        for (int x = 0; x < width; x++) {
            const V v = pixelAt(x, c.next_scanline);
            float jitter = rng.u() - .5f;
            row[x * 3] = encode(v.x, jitter);
            row[x * 3 + 1] = encode(v.y, jitter);
            row[x * 3 + 2] = encode(v.z, jitter);
        }
        JSAMPROW raw = row.data();
        jpeg_write_scanlines(&c, &raw, 1);
    }
    jpeg_finish_compress(&c);
    jpeg_destroy_compress(&c);
    fclose(file);
}
// Perspective checks of the actual final JPEG. Texture samples are bilinear in linear RGB.
inline float srgb(int n) {
    float c = n / 255.f;
    return c < .04045f ? c / 12.92f : powf((c + .055f) / 1.055f, 2.4f);
}
struct Texture {
    unsigned w, h;
    vector<V> tex;
    explicit Texture(const string &source) {
        auto f = fopen(source.c_str(), "rb");
        if (!f) {
            perror(source.c_str());
            exit(1);
        }
        jpeg_decompress_struct c;
        jpeg_error_mgr err;
        c.err = jpeg_std_error(&err);
        jpeg_create_decompress(&c);
        jpeg_stdio_src(&c, f);
        jpeg_read_header(&c, true);
        if (c.image_width < 128 || c.image_width > 8192 || c.image_width != c.image_height * 2) {
            fprintf(stderr, "Expected a 2:1 texture (128 to 8192 pixels wide)\n");
            exit(1);
        }
        c.out_color_space = JCS_RGB;
        jpeg_start_decompress(&c);
        w = c.output_width;
        h = c.output_height;
        tex.resize(w * h);
        vector<Byte> row(w * 3);
        float linear[256];
        for (int k = 0; k < 256; k++)
            linear[k] = srgb(k);
        while (c.output_scanline < h) {
            unsigned y = c.output_scanline;
            JSAMPROW raw = row.data();
            jpeg_read_scanlines(&c, &raw, 1);
            for (unsigned x = 0; x < w; x++)
                tex[y * w + x] = {linear[row[x * 3]], linear[row[x * 3 + 1]], linear[row[x * 3 + 2]]};
        }
        jpeg_finish_decompress(&c);
        jpeg_destroy_decompress(&c);
        fclose(f);
    }
    V sample(float u, float v) const {
        u = u * w - .5f;
        v = v * h - .5f;
        int x0 = floorf(u), y0 = floorf(v);
        auto line = [&](int y) {
            unsigned start = clamp(y, 0, int(h - 1)) * w;
            return mix(tex[start + (x0 + w) % w], tex[start + (x0 + 1 + w) % w], u - x0);
        };
        return mix(line(y0), line(y0 + 1), v - y0);
    }
    // Radians, positive roll raises the galactic plane towards screen right.
    void shot(const string &filename, int width, int height, float lon, float lat,
              float halfWidth = .809784f, float roll = 0, const string &credit = {}) const {
        V front = direction(lon, lat);
        V east = direction(lon + pi * .5f, 0);
        V north = {-sinf(lon) * sinf(lat), cosf(lat), -cosf(lon) * sinf(lat)};
        V right = east * cosf(roll) - north * sinf(roll);
        V up = east * sinf(roll) + north * cosf(roll);
        writeJpeg(filename, width, height, 96, [&](int i, int j) {
            float u = (2 * (i + .5f) - width) / width * halfWidth;
            float v = (height - 2 * (j + .5f)) / width * halfWidth;
            V p = (front + right * u + up * v).normal();
            return sample(.5f + atan2f(p.x, p.z) / (2 * pi),
                          .5f - asinf(clamp(p.y, -1.f, 1.f)) / pi);
        }, credit);
    }
    bool check() const {
        auto code = [](V v) {
            return V{float(encode(v.x, 0)), float(encode(v.y, 0)),
                     float(encode(v.z, 0))};
        };
        auto diff = [&](V a, V b) {
            V c = code(a) - code(b);
            return (abs(c.x) + abs(c.y) + abs(c.z)) / 3.f;
        };
        double seam = 0, neighbours = 0, north = 0, south = 0;
        for (unsigned y = 0; y < h; y++) {
            auto line = &tex[y * w];
            seam += diff(line[0], line[w - 1]);
            for (unsigned x = 1; x <= 24; x++)
                neighbours += (diff(line[x - 1], line[x]) + diff(line[w - x - 1], line[w - x])) / 48.f;
        }
        for (unsigned i = 0; i < w; i++) {
            north += diff(tex[0], tex[i]) / w;
            south += diff(tex[w * (h - 1)], tex[w * (h - 1) + i]) / w;
        }
        printf("mean absolute RGB across seam: %.4f, neighbours: %.4f, mean difference from reference "
               "longitude north/south: %.4f / %.4f\n",
               seam / h, neighbours / h, north, south);
        return seam / h < neighbours / h + 1.5 && north < 3. && south < 3.;
    }
};
} // namespace panorama
