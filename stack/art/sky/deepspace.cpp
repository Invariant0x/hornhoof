// Procedural, periodic astronomical environment map. No source photographs.
// Usage and dependencies are listed in README.md.
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <thread>
#include <vector>
#include <jpeglib.h>
using namespace std;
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
inline float sq(float x) {
    return x * x;
}
inline float smooth(float x) {
    return x * x * (3 - 2 * x);
}
inline float step(float lo, float hi, float x) {
    return smooth(clamp((x - lo) / (hi - lo), 0.f, 1.f));
}
inline float bell(float x) {
    return expf(-x * x);
}
inline float mix(float a, float b, float k) {
    return a + (b - a) * k;
}
inline V mix(V a, V b, float k) {
    return a + (b - a) * k;
}
inline V ray(float x, float y) {
    return V{x, y, 1}.normal();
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
float lut[32 * 32 * 32];
void initNoise() {
    Random rng{4928632};
    for (float &n : lut)
        n = rng.u() * 2 - 1;
}
inline float noise(V p) {
    int x = floorf(p.x), y = floorf(p.y), z = floorf(p.z);
    float ax = smooth(p.x - x), ay = smooth(p.y - y), az = smooth(p.z - z);
    int xa = x & 31, xb = (x + 1) & 31, ya = (y & 31) * 32, yb = ((y + 1) & 31) * 32;
    auto row = [&](int offset) { return mix(lut[offset + xa], lut[offset + xb], ax); };
    auto plane = [&](int offset) { return mix(row(offset + ya), row(offset + yb), ay); };
    return mix(plane((z & 31) * 1024), plane(((z + 1) & 31) * 1024), az);
}
inline V rotate(V a) {
    return {a.y * .8f + a.z * .6f, -a.x * .8f + a.y * .36f - a.z * .48f,
            -a.x * .6f - a.y * .48f + a.z * .64f};
}
inline float fbm(V p, int n, float falloff = .55f) {
    float sum = 0, amplitude = 1;
    for (int i = 0; i < n; i++) {
        sum += amplitude * noise(p);
        p = rotate(p) * 2.033f + V{15.411f, 2.41f, 8.464f};
        amplitude *= falloff;
    }
    return sum;
}
inline V drift(V p, int n) {
    return {fbm(p, n), fbm(p + V{6, 11, 16}, n), fbm(p + V{5, 17, 2}, n)};
}
struct Source {
    V p;
    float strength, scale, warm;
};
const Source lights[] = {
    {ray(-.691f, -.104f), 2.16f, .092f, .88f},        {ray(-.413f, -.291f), 1.31f, .126f, .22f},
    {ray(-.2f, -.359f), .76f, .091f, .57f},           {ray(.262f, .379f), .77f, .119f, .62f},
    {ray(.601f, .282f), 2.0f, .124f, .98f},           {ray(.817f, .13f), .64f, .1f, .26f},
    {{.9946f, .0681f, .0712f}, 1.96f, .227f, .41f},   {{-.9896f, -.129f, .059f}, 1.73f, .195f, .23f},
    {{.1970f, .3528f, -.9147f}, 2.43f, .19f, .53f},   {{-.6721f, .5431f, -.5029f}, 1.93f, .19f, .77f},
    {{-.3161f, -.3110f, -.8962f}, 1.75f, .185f, .19f}};
float spark(V p, V q, float scale) {
    return max(0.f, 2 - 2 * p.dot(q)) / (scale * scale);
}
struct Sample {
    V light;
    float dust;
};
Sample clouds(V d) {
    // Four emission regions and a foreground absorption layer, in angular
    // coordinates. Evaluating all fields on the unit ray avoids any UV seam.
    V base = {.00073f, .00156f, .00487f}, blue = {.067f, .301f, 1.f}, teal = {.087f, .72f, .992f};
    V rose = {1.f, .286f, .442f}, lilac = {.532f, .268f, 1.f};
    const V plane{.319f, .941f, -.035f};
    float broad = d.dot(plane);
    const float hemisphere = step(-.36f, .28f, broad);
    V q = d * 5.726f + V{47.174f, 27.71f, 1.125f};
    V macro = drift(q, 5);
    V flow = q + macro * .68f;
    V w = flow + drift(flow * 2.642f, 5) * .13f;
    float zone = fbm(d * 3.948f + V{11.196f, 9.854f, 2.499f}, 5);
    float dust = fbm(w * 3.219f, 7, .572f);
    float filament = fbm(w * 8.783f, 6, .59f);
    float fractal = fbm(w * 1.08f, 8, .582f);
    float ridge = abs(broad) - .331f + zone * .085f + macro.x * .064f + fractal * .046f;
    float veil = dust * .022f + filament * .006f;
    float distance = ridge + veil;
    float exposure = 0, temperature = 0;
    for (const auto &lamp : lights) {
        float a = spark(d, lamp.p.normal(), lamp.scale);
        if (a > 12.f)
            continue;
        float tint = lamp.strength * (.72f * expf(-a) + .29f * expf(-.31f * a));
        exposure += tint;
        temperature += tint * lamp.warm;
    }
    float low = .38f + .32f * step(-.6f, .67f, zone);
    exposure += low;
    temperature = (temperature + low * hemisphere * .7f) / exposure;
    float heat = step(-.1f, 1.14f, temperature + .36f * macro.z + .27f * fractal);
    V cold = mix(blue, teal, step(-.82f, .67f, macro.y) * .78f);
    V rim = mix(lilac, rose, heat * .92f);
    V gas = mix(cold, rim, .11f + heat * .68f);
    float mottled = expf(.42f * fractal + .74f * dust + .38f * filament);
    V field = base * (.72f + .27f * zone);
    field = field + blue * (.00154f * expf(macro.y + .56f * fractal));
    float haze = bell((ridge + .049f) / .185f) * .009f * expf(fractal * .56f - dust * .19f);
    float halo = bell((distance + .042f) / .082f) * .033f * mottled;
    float back = bell((distance - .002f) / .032f) * .074f * expf(-.82f * dust + .24f * filament);
    float heatline = bell(distance / .006f) * .132f * expf(.48f * filament);
    float glow = powf(exposure, 1.77f) * 1.35f;
    float layer = step(-.019f, .013f, distance);
    V nebula = (gas * (halo + back) + rim * heatline) * glow;
    nebula = nebula * mix(1.f, .068f, layer);
    V rimlight = mix(rose, V{1, .716f, .534f}, heat);
    nebula = nebula + rimlight * (.118f * bell(distance / .0029f) * glow * expf(filament * .87f));
    float folds = fbm(w * .81f + V{4.123f, 0, 5.636f}, 7, .61f);
    float lace = fbm(w * 4.711f + V{12.443f, 0, 5.959f}, 7, .607f);
    float sheet = distance - .054f + .047f * folds + .013f * lace;
    float cloudlet = bell(sheet / .074f) * .021f * expf(.67f * lace + .41f * filament);
    float litcap = .03f * bell(sheet / .006f) * expf(.61f * lace);
    nebula = nebula + (gas * cloudlet + rim * litcap) * exposure;
    float soot = step(-.17f, .66f, folds + .33f * lace);
    float cover = (1.f - .87f * soot * bell((distance - .037f) / .093f));
    field = field + (nebula + gas * (haze * exposure)) * cover;
    // Light from young stars travels along the edge of the cloud.
    for (const auto &lamp : lights) {
        float r2 = spark(d, lamp.p.normal(), lamp.scale);
        if (r2 > 2.f)
            continue;
        float intensity = .103f / (r2 + .011f) * expf(-r2 * 2.51f) * lamp.strength;
        float focus = (.129f + 1.032f * bell(distance / .047f)) * cover * (1.11f - .87f * layer);
        field =
            field + mix(blue, rose, lamp.warm) * intensity * focus * expf(-.51f * lace - .36f * filament);
    }
    // A more distant ribbon, with a different orbital inclination.
    float tilt = d.dot(V{.615f, .145f, .774f}) + .064f * macro.y + .036f * zone + .011f * dust;
    float polarWeight = step(.18f, .69f, abs(d.y)) * (1 - step(.87f, 1.03f, d.z));
    float polarDust = step(-.15f, .75f, fractal + filament * .16f);
    float polarExposure = .301f + 3.57f * step(-.459f, .624f, macro.z);
    float spine = tilt + .053f * folds + .022f * lace;
    float ridge2 = bell(spine / .033f) + bell((spine - .067f) / .024f) * .42f;
    V polarHue =
        mix(V{.064f, .351f, 1.12f}, V{.735f, .286f, .355f}, step(-.69f, .875f, macro.x + .217f * lace));
    float stream = (.031f * ridge2 + .009f * bell(tilt / .171f)) * (1 - .94f * polarDust);
    field = field + polarHue * (polarWeight * polarExposure * stream * expf(.36f * lace + .47f * dust));
    // An intermediate blue reflection veil behind the edge; star-forming
    // knots are kept compact so the long surrounding wisps remain dim.
    float core = bell((distance - .001f) / .017f) * expf(1.12f * dust + 1.01f * lace);
    float pillar = bell((distance + .064f + .024f * folds) / .048f);
    float ripples = expf(.57f * filament - .61f * fractal + .79f * lace);
    field = field + V{.096f, .308f, .962f} * (.027f * pillar * ripples * glow * cover);
    field = field + mix(V{.496f, .255f, .621f}, V{1.f, .418f, .281f}, heat) * (.064f * glow * core * cover);
    // Select dense, internal folds of the ribbon for smaller warm points.
    float cores = step(.638f, 1.44f, filament * .55f + lace * .62f + folds * .59f) * ridge2;
    field = field + V{1.f, .434f, .326f} * (cores * polarWeight * polarExposure * .145f);
    return {field, cover * (.17f + min(.7f, haze * 18 + halo * 4))};
}

struct Sky {
    int width, height;
    float rad;
    vector<Sample> pixels;
    vector<V> rays;
    Sky(int w) : width(w), height(w / 2), rad(2 * pi / w), pixels(w * (w / 2)), rays(w * (w / 2)) {}
    int index(int x, int y) const { return y * width + (x + width) % width; }
    static V direction(float lon, float lat) {
        float s = cosf(lat);
        return {s * sinf(lon), sinf(lat), s * cosf(lon)};
    }
    void build(int threads) {
        vector<thread> jobs;
        for (int i = 0; i < threads; i++)
            jobs.emplace_back([this, i, threads]() {
                for (int y = i; y < height; y += threads) {
                    float lat = pi * .5f - (y + .5f) * rad;
                    for (int x = 0; x < width; x++) {
                        int id = index(x, y);
                        V aim = direction((x + .5f) * rad - pi, lat);
                        rays[id] = aim;
                        pixels[id] = clouds(aim);
                    }
                }
            });
        for (auto &j : jobs)
            j.join();
    }
    void star(V center, float size, float power, V color, bool bright = false) {
        center = center.normal();
        float lon = atan2f(center.x, center.z), lat = asinf(clamp(center.y, -1.f, 1.f));
        float u = (lon + pi) / rad - .5f, v = (pi * .5f - lat) / rad - .5f;
        float outer = (bright ? 36.f : 3.f) * size;
        float range = max(1.f, outer / rad);
        int xmin = max(0, (int)floorf(v - range)), xmax = min(height - 1, (int)ceilf(v + range));
        V east = {cosf(lon), 0, -sinf(lon)};
        V north = {-center.y * sinf(lon), cosf(lat), -center.y * cosf(lon)};
        for (int y = xmin; y <= xmax; y++) {
            float c = cosf(pi * .5f - (y + .5f) * rad);
            const int a = min(width / 2, (int)ceilf(range * 1.09f / c));
            const int start = (int)roundf(u) - a;
            const int end = start + min(width, 2 * a + 1);
            for (int x = start; x < end; x++) {
                int id = index(x, y);
                V delta = rays[id] - center;
                float r = delta.dot(delta) / (size * size);
                if (r > sq(bright ? 36.f : 3.f))
                    continue;
                float glow = expf(-1.48f * r);
                if (!bright)
                    glow += .021f * expf(-.28f * r);
                if (bright) {
                    float dx = delta.dot(east) / size, dy = delta.dot(north) / size;
                    glow += .064f * expf(-.092f * r) + .0025f * expf(-.0036f * r);
                    glow += .119f * expf(-.117f * sqrtf(r)) * bell(min(abs(dx), abs(dy)) * 3.6f);
                }
                pixels[id].light = pixels[id].light + color * (power * glow);
            }
        }
    }
    void stars() {
        Random rng{842773};
        V blue = {.183f, .458f, 1.f}, cream = {1, .638f, .428f}, white = {.87f, .93f, 1.f};
        auto color = [&]() {
            return rng.u() > .87f ? mix(white, cream, rng.u()) : mix(white, blue, sqrtf(rng.u()));
        };
        for (int i = 0; i < 182000; i++) {
            V p = rng.uniform();
            int x = int((atan2f(p.x, p.z) + pi) / rad),
                y = clamp((int)((pi * .5f - asinf(p.y)) / rad), 0, height - 1);
            float dust = pixels[index(x, y)].dust;
            if (dust * 1.8f < rng.u())
                continue;
            float m = powf(rng.u(), 22.f);
            star(p, .00052f + .00053f * m, .06f + m * .936f, color());
        }
        for (int i = 0; i < 65; i++) {
            V p = rng.uniform();
            float s = rng.u() * .033f + .004f;
            for (int j = 0; j < 226; j++)
                star(p + V{rng.g(), rng.g(), rng.g()} * (s * (.5f + rng.u())), .000645f, .212f * rng.u(),
                     color());
            star(p, .00127f, 1.004f, color(), true);
        }
        for (const auto &l : lights) {
            for (int i = 0; i < 185; i++) {
                star(l.p + V{rng.g(), rng.g(), rng.g()} * .021f, .000716f, .318f * rng.u(), color());
            }
            star(l.p, .00152f, 3.31f, mix(white, cream, l.warm * .53f), true);
        }
        for (V p : {ray(.646f, .356f), ray(-.733f, -.285f), ray(.45f, -.278f), ray(-.215f, -.343f),
                    ray(-.663f, .287f), ray(.129f, .293f)}) {
            for (int i = 0; i < 248; i++) {
                V pt = p + V{rng.g(), rng.g(), rng.g()} * (.006f + .026f * rng.u());
                float power = rng.u();
                star(pt, .00051f + .00043f * power, powf(power, 6.f) * .912f, color());
            }
            star(p, .0016f, 1.97f, V{.228f, .502f, 1.f}, true);
        }
        for (V p : {ray(.665f, .282f), ray(-.649f, -.108f), ray(-.415f, -.263f), ray(.442f, .348f),
                    ray(.774f, .071f), ray(-.748f, -.249f)}) {
            for (int i = 0; i < 26; i++) {
                V pt = p + V{rng.g(), rng.g(), rng.g()} * (.018f + .029f * rng.u());
                float m = powf(rng.u(), 6);
                star(pt, .00072f + .00073f * m, .078f + m * 2.f, mix(cream, blue, rng.u()), m > .48f);
            }
        }
        for (V p : {ray(-.532f, .147f), ray(.586f, -.193f), ray(-.249f, .291f), ray(-.577f, -.102f)})
            star(p, .00163f, 3.96f, mix(blue, white, .47f), true);
    }
};

Byte encode(float value, float jitter) {
    float x = max(value, 0.f);
    x = x / (1 + x);
    float c = x < .0031308f ? 12.92f * x : 1.055f * powf(x, 1 / 2.4f) - .055f;
    return (Byte)clamp(255 * c + jitter + .5f, 0.f, 255.f);
}
void writeSky(const string &path, const Sky &sky, int quality) {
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
    c.image_width = sky.width;
    c.image_height = sky.height;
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
    vector<Byte> row(sky.width * 3);
    Random rng{89187321};
    while (c.next_scanline < c.image_height) {
        for (int x = 0; x < sky.width; x++) {
            const auto &pixel = sky.pixels[c.next_scanline * sky.width + x];
            const auto &v = pixel.light;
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
float srgb(int n) {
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
    void shot(string filename, int width, int height, float lon, float lat) const {
        V front = Sky::direction(lon, lat);
        V right = Sky::direction(lon + pi * .5f, 0);
        V up = {-sinf(lon) * sinf(lat), cosf(lat), -cosf(lon) * sinf(lat)};
        Sky shot(width);
        shot.height = height;
        shot.pixels.resize(width * height);
        auto undo = [](float t) { return t / (1.00001f - t); };
        for (int j = 0; j < height; j++)
            for (int i = 0; i < width; i++) {
                float u = (2 * (i + .5f) - width) / width * .809784f;
                float v = (height - 2 * (j + .5f)) / width * .809784f;
                V p = (front + right * u + up * v).normal();
                V a = sample(.5f + atan2f(p.x, p.z) / (2 * pi), .5f - asinf(clamp(p.y, -1.f, 1.f)) / pi);
                shot.pixels[j * width + i].light = {undo(a.x), undo(a.y), undo(a.z)};
            }
        writeSky(filename, shot, 96);
    }
    bool check() const {
        auto code = [](V v) {
            return V{float(encode(v.x / (1.00001f - v.x), 0)), float(encode(v.y / (1.00001f - v.y), 0)),
                     float(encode(v.z / (1.00001f - v.z), 0))};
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
int review(const string &filename, const string &dst) {
    Texture sky(filename);
    sky.shot(dst + "-front.jpg", 1600, 960, 0, 0);
    sky.shot(dst + "-seam.jpg", 960, 576, pi, 0);
    sky.shot(dst + "-north.jpg", 800, 480, 0, pi * .5f);
    sky.shot(dst + "-south.jpg", 800, 480, 0, -pi * .5f);
    sky.shot(dst + "-right.jpg", 960, 576, pi * .5f, 0);
    sky.shot(dst + "-left.jpg", 960, 576, -pi * .5f, 0);
    return sky.check() ? 0 : 1;
}

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "Usage: sky FILE.jpg WIDTH THREADS or sky --review FILE.jpg OUTPUT_PREFIX\n");
        return 2;
    }
    if (string(argv[1]) == "--review")
        return review(argv[2], argv[3]);
    const int width = atoi(argv[2]);
    if (width < 128 || width > 8192 || width % 16)
        return 2;
    initNoise();
    Sky sky(width);
    sky.build(clamp(atoi(argv[3]), 1, 16));
    sky.stars();
    writeSky(argv[1], sky, 94);
    return 0;
}
