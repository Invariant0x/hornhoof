// Sky 01. Linear plates from NASA SVS 4851, Ernie Wright (USRA).
// https://science.nasa.gov/svs/deep-star-maps-2020/ — see README for sources.
#include "sky_image.hpp"
#include "svs_exr.hpp"

namespace {
using namespace std;
using namespace panorama;

constexpr int width = 6144, height = width / 2;
constexpr float degree = pi / 180.f;
const string credit = "Source data: NASA Scientific Visualization Studio, Deep Star Maps 2020, "
                      "Ernie Wright (USRA). Gaia DR2: Gaia team/ESA. Hipparcos-2 and Tycho-2. "
                      "https://science.nasa.gov/svs/deep-star-maps-2020/ "
                      "Resampling and colour treatment: Hornhoof.";
struct Flux {
    float faint = 0, bright = 0, redMinusBlue = 0;
};

// Both inputs and the output share the same spherical UVs. Integrate a
// source pixel over the destination cells it actually covers: one to four.
void expose(vector<Flux> &field, const string &file, bool foreground) {
    const int size = foreground ? 16384 : 8192;
    const float scale = float(width) / size;
    svs::read(file, size, [&](int y, const float *red, const float *green, const float *blue) {
        const int row = int(y * scale);
        const float top = min(scale, (row + 1) - y * scale);
        for (int x = 0; x < size; ++x) {
            const float l = red[x] * .2126f + green[x] * .7152f + blue[x] * .0722f;
            if (l == 0) continue;
            const int col = int(x * scale);
            const float left = min(scale, (col + 1) - x * scale);
            auto add = [&](int i, float weight) {
                if (foreground) {
                    field[i].bright += l * weight;
                    field[i].redMinusBlue += (red[x] - blue[x]) * weight;
                } else {
                    field[i].faint += l * weight;
                }
            };
            const int i = row * width + col;
            add(i, left * top);
            if (left < scale) add(i + 1, (scale - left) * top);
            if (top < scale) {
                add(i + width, left * (scale - top));
                if (left < scale) add(i + width + 1, (scale - left) * (scale - top));
            }
        }
    });
}

// Optical diffusion from just the brightest cores. Calculate it before
// widening the star images so a single star keeps the same power at any pole.
vector<float> scatteredLight(const vector<Flux> &field) {
    vector<float> glow(field.size());
    constexpr int radius = 9;
    // Squared chord lengths remain accurate where the meridians converge.
    vector<float> chord2(width / 2 + 1);
    for (int i = 0; i <= width / 2; ++i) {
        const float chord = (width / pi) * sinf(i * pi / width);
        chord2[i] = chord * chord;
    }
    auto parallel = [](int y) { return sinf(pi * (y + .5f) / height); };
    for (int y = 0; y < height; ++y) {
        for (int x = 0; x < width; ++x) {
            const float power = field[y * width + x].bright;
            if (power < .045f) continue;
            for (int dy = -radius; dy <= radius; ++dy) {
                if (y + dy < 0 || y + dy >= height) continue;
                auto row = glow.data() + (y + dy) * width;
                const float scale = parallel(y) * parallel(y + dy);
                for (int dx = 0; dx <= width / 2; ++dx) {
                    const float distance2 = chord2[abs(dy)] + scale * chord2[dx];
                    if (distance2 > radius * radius) break;
                    const float profile = .122f * expf(-.64f * distance2) + .005f * expf(-.08f * distance2);
                    const float light = (power - .045f) * profile;
                    row[(x + dx) % width] += light;
                    if (dx && dx != width / 2) row[(x + width - dx) % width] += light;
                }
            }
        }
    }
    return glow;
}

// A point in the SVS star plate has a constant footprint in image pixels.
// Restore its angular width in the longitude direction near both poles.
void polarImages(vector<Flux> &field) {
    vector<Flux> source(width);
    for (int y = 0; y < height; ++y) {
        const float latitude = pi * (.5f - (y + .5f) / height);
        const float sigma = .54f * abs(tanf(latitude));
        if (sigma < .3f) continue;
        auto row = field.data() + y * width;
        copy_n(row, width, source.begin());
        const int radius = min(width / 2, int(ceilf(3 * sigma)));
        vector<float> profile(radius + 1);
        for (int i = 1; i <= radius; ++i) profile[i] = expf(-.5f * (i / sigma) * (i / sigma));
        for (int x = 0; x < width; ++x) {
            const auto &star = source[x];
            if (star.bright < .001f) continue;
            for (int i = -radius; i <= radius; ++i) {
                if (!i) continue;
                auto &dst = row[(x + i + width) % width];
                const float f = profile[abs(i)];
                if (star.bright * f > dst.bright) {
                    dst.bright = star.bright * f;
                    dst.redMinusBlue = star.redMinusBlue * f;
                }
            }
        }
    }
}

// A local estimate of unresolved starlight, with periodic longitude.
// Filter only the faint layer: single sources remain sharp in the other.
vector<float> localMean(const vector<Flux> &field, int radius) {
    vector<float> horizontal(field.size()), result(field.size());
    const float divisor = 1.f / (2 * radius + 1);
    for (int y = 0; y < height; ++y) {
        auto src = &field[y * width];
        double sum = 0;
        for (int x = -radius; x < radius; ++x) sum += src[(x + width) % width].faint;
        for (int x = 0; x < width; ++x) {
            sum += src[(x + radius) % width].faint;
            horizontal[y * width + x] = float(sum) * divisor;
            sum -= src[(x + width - radius) % width].faint;
        }
    }
    vector<double> sum(width);
    for (int y = -radius; y < height; ++y) {
        const int add = min(height - 1, y + radius) * width;
        const int take = max(0, y - radius) * width;
        for (int x = 0; x < width; ++x) {
            sum[x] += horizontal[add + x];
            if (y >= 0) {
                result[y * width + x] = float(sum[x]) * divisor;
                sum[x] -= horizontal[take + x];
            }
        }
    }
    return result;
}

float gaussian(float t) {
    return expf(-t * t);
}

V grade(Flux f, float near, float wide, float scatter, float longitude, float latitude) {
    const float centre = gaussian(longitude / 17.f) * gaussian(latitude / 4.55f);
    const float disk = gaussian(latitude / 6.00f);
    const float haze = .67f * near + .33f * f.faint;
    const float contrast = clamp((near + .002f) / (wide + .002f), .34f, 1.65f);
    const float light = powf(8.65f * haze, 2.04f) * (.071f + .42f * disk + 1.86f * centre) * contrast;
    const V dark{.0043f, .0048f, .0051f};
    const V gas = mix(V{.395f, .76f, .986f}, V{.73f, 1.24f, 1.23f}, min(1.f, light * 1.34f));

    // Compress colour differences without turning all the catalogued stars blue.
    const float warmth = clamp(f.redMinusBlue / (f.bright + 1e-6f), -1.f, 1.f);
    const V stellar{.944f + .15f * warmth, 1.f, 1.045f - .17f * warmth};
    const float spark = powf(25.f * max(0.f, f.bright - .00185f), 1.22f);
    // Small isolated peaks in the faint catalogue remain visible on the film.
    const float peaks = max(0.f, f.faint - near - .009f) * 63.f;
    const float glint = peaks * peaks * min(1.f, near * 22.f) * disk;
    const V energy = dark + gas * light + stellar * (spark + glint) + V{.58f, .92f, 1.2f} * scatter;
    auto film = [](float c) { return 1 - expf(-c); };
    return {film(energy.x), film(energy.y), film(energy.z)};
}

void bake(const string &galaxy, const string &stars, const string &output) {
    vector<Flux> field(width * height);
    expose(field, galaxy, false);
    expose(field, stars, true);
    const auto near = localMean(field, 1);
    const auto wide = localMean(field, 10);
    const auto glow = scatteredLight(field);
    polarImages(field);
    writeJpeg(output, width, height, 94, [&](int x, int y) {
        const int i = y * width + x;
        const float lon = 180.f - (x + .5f) * (360.f / width);
        const float lat = 90.f - (y + .5f) * (180.f / height);
        return grade(field[i], near[i], wide[i], glow[i], lon, lat);
    }, credit);
}

// Guard against an off-centre galaxy, washed shadows or a missing bright
// catalogue. Use the decoded image so these checks include JPEG losses.
bool exposureCheck(const Texture &map) {
    int dark = 0, stars = 0, centralPixels = 0;
    double centre = 0;
    for (int y = 0; y < height; ++y) {
        for (int x = 0; x < width; ++x) {
            const float light = map.tex[y * width + x].dot({.2126f, .7152f, .0722f});
            dark += light < .01f;
            const float latitude = abs(y + .5f - height / 2);
            if (latitude < height / 30.f && abs(x + .5f - width / 2) < width / 30.f) {
                centre += light;
                ++centralPixels;
            }
            if (latitude > height / 6.f && latitude < height / 3.f) stars += light > .64f;
        }
    }
    const double pixels = width * height;
    const double mean = centre / centralPixels;
    printf("central mean luminance: %.4f, near black: %.2f%%, bright off-plane pixels: %d\n",
           mean, dark * 100. / pixels, stars);
    return mean > .1 && mean < .5 && dark > .8 * pixels && stars > 1000;
}

bool inspect(const string &filename, const string &prefix) {
    const Texture map(filename);
    if (map.w != width || map.h != height) {
        fprintf(stderr, "Expected a 6144 x 3072 panorama\n");
        return false;
    }
    auto camera = [&](string name, float longitude, float latitude, float roll = 0) {
        constexpr int w = 1200, h = 675;
        map.shot(prefix + "-" + name + ".jpg", w, h, -longitude * degree, latitude * degree,
                 tanf(15 * degree) * w / h, roll * degree, credit);
    };
    camera("centre", 0, 0);
    camera("drift", 25, -7, 10);
    camera("orbit", 19, -1, 12);
    camera("left", 90, 0);
    camera("right", -90, 0);
    camera("seam", 180, 0);
    camera("north", 0, 90);
    camera("south", 0, -90);
    map.shot(prefix + "-detail.jpg", 960, 540, -10 * degree, -3 * degree,
             tanf(15 * degree), 10 * degree, credit);
    writeJpeg(prefix + "-sphere.jpg", width / 4, height / 4, 95, [&](int x, int y) {
        V average{};
        for (int j = 0; j < 4; ++j)
            for (int i = 0; i < 4; ++i)
                average = average + map.tex[(4 * y + j) * width + 4 * x + i];
        return average * .0625f;
    }, credit);
    return map.check() && exposureCheck(map);
}
} // namespace

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "Usage: stellar BACKGROUND.exr FOREGROUND.exr OUTPUT.jpg\n"
                        "       stellar --review FILE.jpg OUTPUT_PREFIX\n");
        return 2;
    }
    try {
        if (std::string(argv[1]) == "--review") return inspect(argv[2], argv[3]) ? 0 : 1;
        bake(argv[1], argv[2], argv[3]);
        return 0;
    } catch (const std::exception &error) {
        fprintf(stderr, "%s\n", error.what());
        return 1;
    }
}
