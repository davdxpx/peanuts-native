// PNRT: host test of the caps a companion package meets (run on a PC, no game). A package is data from outside the app: its numbers
// and files must not make the runtime allocate or loop without bound.
//   1. a manifest's rects, canvases, repeats and marker counts are capped where they are read;
//   2. an image drawn into a rect far wider than the canvas costs the visible columns, not the rect's, and draws the same pixels;
//   3. package JSON nested deeper than 512 is refused, also through brackets inside strings;
//   4. an MSBT whose labels all name one long message decodes within a few times its text section;
//   5. a DDS or an XTX texture whose header asks for more pixels than the file holds is refused before any allocation.
// Usage: limits_test.
#include <algorithm>
#include <array>
#include <cstdio>
#include <cstring>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <set>
#include <span>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include <sys/resource.h>

#include <nlohmann/json.hpp>

#include "core/mods/mod_msbt.h"
#include "core/mods/mod_package_io.h"
#include "core/mods/mod_ui.h"
// The image decoders are private statics of ModRuntime; this test reaches them the blunt way.
#define private public
#include "core/mods/mod_runtime.h"
#undef private

namespace {

int g_failures = 0;
void Check(bool ok, const std::string& what) {
    std::printf("%s %s\n", ok ? "ok  " : "FAIL", what.c_str());
    g_failures += !ok;
}

long MaxRssKib() {
    rusage u{};
    getrusage(RUSAGE_SELF, &u);
    return u.ru_maxrss;
}

using namespace Core::Mods;

// ---- 1 ------------------------------------------------------------------------------------------
void TestManifest() {
    std::printf("-- manifest caps\n");
    const auto json = nlohmann::json::parse(R"({
      "format": 1, "title_id": "0100000000010000", "name": "limits",
      "canvas_w": 99999, "canvas_h": 4000000000, "canvas_alt": {"w": 70000, "h": 1620},
      "map": {"areas": {"a": {"dynamic_markers": [{"group": "g", "count": 100000000, "x": "mx", "y": "my"}]}}},
      "pages": [{"id": "main", "scrolls": [{"id": "s", "rect": [0, 0, 2147483647, 10]}],
        "widgets": [
          {"type": "rect", "rect": [-2147483648, 0, 2147483647, 2000000000.5], "color": "#FF000000", "repeat": 1000000000},
          {"type": "rect", "rect": [10, 20, 300, 40], "rect_alt": [1, 2, 3, 4], "color": "#FF000000", "repeat": 16640, "repeat_dy": 2432}
        ]}]})");
    Manifest m;
    Check(ParseDualScreenManifest(json, m), "the manifest parses");
    Check(m.canvas_w == 8192 && m.canvas_h == 8192, "canvas_w/h capped at 8192");
    Check(m.canvas_alt_w == 8192 && m.canvas_alt_h == 1620, "canvas_alt capped at 8192");
    const auto& area = m.map_areas.at("a");
    Check(!area.dynamic_markers.empty() && area.dynamic_markers[0].count == 4096, "dynamic marker count capped at 4096");
    const auto& page = m.pages.at(0);
    Check(!page.scrolls.empty() && page.scrolls[0].rect[2] == (1 << 20), "scroll region rect capped at 1 << 20");
    const auto& big = page.widgets.at(0);
    Check(big.rect == std::array<s32, 4>{-(1 << 20), 0, 1 << 20, 1 << 20}, "widget rect capped at +-(1 << 20)");
    Check(big.repeat == 65536, "widget repeat capped at 65536");
    // A package's ordinary values stay as written (the largest published: repeat 16640, repeat_dy 2432)
    const auto& plain = page.widgets.at(1);
    Check(plain.rect == std::array<s32, 4>{10, 20, 300, 40} && plain.repeat == 16640 && plain.repeat_dy == 2432,
          "values under the caps are kept");
}

// ---- 2 ------------------------------------------------------------------------------------------
void TestWideRect() {
    std::printf("-- an image in a rect far wider than the canvas\n");
    Image img;
    img.w = 7;
    img.h = 5;
    for (u32 i = 0; i < img.w * img.h; ++i) img.pixels.push_back(0xFF000000u | (i * 0x0A0B0Cu));
    // Same pixels as the plain floor mapping, clipped (opaque texels are stored as they are)
    Canvas c;
    c.Resize(64, 64);
    c.Clear(0xFF101010u);
    c.SetClip(3, 2, 50, 60);
    const s32 x = -37, y = 5, rw = 150, rh = 40;
    c.DrawImageRegion(x, y, rw, rh, img, 0, 0, 7, 5, 0xFFFFFFFFu, false, false);
    bool same = true;
    for (s32 py = 0; py < 64; ++py) {
        for (s32 px = 0; px < 64; ++px) {
            u32 want = 0xFF101010u;
            if (px >= 3 && px < 53 && py >= 2 && py < 62 && px >= x && px < x + rw && py >= y && py < y + rh) {
                const s32 sx = static_cast<s32>(s64{px - x} * 7 / rw), sy = static_cast<s32>(s64{py - y} * 5 / rh);
                want = img.pixels[static_cast<size_t>(sy) * 7 + sx];
            }
            same = same && c.Pixels()[static_cast<size_t>(py) * 64 + px] == want;
        }
    }
    Check(same, "a clipped blit draws the pixels of the floor mapping");

    const long before = MaxRssKib();
    Canvas wide;
    wide.Resize(64, 64);
    wide.Clear(0);
    wide.DrawImageRegion(-(1 << 27), 0, 1 << 28, 64, img, 0, 0, 7, 5, 0xFFFFFFFFu, false, false);
    wide.DrawImageRegion(-(1 << 27), 0, 1 << 28, 64, img, 0, 0, 7, 5, 0x80FFFFFFu, true, false);
    const long grew = MaxRssKib() - before;
    Check(grew < 64 * 1024, "a 2^28-px-wide rect: memory grows by " + std::to_string(grew / 1024) +
                                " MiB (under 64; FAIL = a table entry per column of the rect)");
    // Its bounding box reaches past the s32 range: clamped before the integer cast (a smoke run; the old cast was undefined,
    // which in practice drew nothing too)
    wide.DrawImageRegionRotated(1 << 30, 1 << 30, 1 << 30, 1 << 30, img, 0, 0, 7, 5, 0xFFFFFFFFu, 0.5f);
}

// ---- 3 ------------------------------------------------------------------------------------------
std::vector<u8> Bytes(const std::string& s) {
    return {s.begin(), s.end()};
}

void TestDeepJson() {
    std::printf("-- deep package JSON\n");
    const auto nested = [](size_t n) { return std::string(n, '[') + std::string(n, ']'); };
    Check(!ParsePackageJsonBytes(Bytes(nested(512))).is_discarded(), "512 levels: kept");
    Check(ParsePackageJsonBytes(Bytes(nested(513))).is_discarded(), "513 levels: refused");
    Check(ParsePackageJsonBytes(Bytes(nested(200000))).is_discarded(), "200000 levels: refused");
    const std::string in_string = "{\"a\": \"" + nested(5000) + "\", \"b\": [[1]]}";
    const auto j = ParsePackageJsonBytes(Bytes(in_string));
    Check(!j.is_discarded() && j.at("a").get<std::string>().size() == 10000, "brackets inside a string count for nothing");
    Check(ParsePackageJsonBytes(Bytes("{\"a\": [1,")).is_discarded(), "invalid JSON: refused as before");
    Check(ParsePackageJsonBytes(Bytes(R"({"pages":[{"id":"main","widgets":[]}]})")) ==
              nlohmann::json::parse(R"({"pages":[{"id":"main","widgets":[]}]})"),
          "an ordinary manifest parses to the same value");
}

// ---- 4 ------------------------------------------------------------------------------------------
void Put16(std::vector<u8>& b, size_t at, u16 v) {
    std::memcpy(b.data() + at, &v, 2);
}
void Put32(std::vector<u8>& b, size_t at, u32 v) {
    std::memcpy(b.data() + at, &v, 4);
}

/// A little-endian UTF-8 MSBT: `labels` names in one LBL1 bucket (repeated `buckets` times), every one on TXT2 entry `index`,
/// TXT2 holding the given messages.
std::vector<u8> MakeMsbt(const std::vector<std::pair<std::string, u32>>& labels, u32 buckets,
                         const std::vector<std::string>& messages) {
    std::vector<u8> lbl(4 + buckets * 8);
    Put32(lbl, 0, buckets);
    for (u32 b = 0; b < buckets; ++b) {
        Put32(lbl, 4 + b * 8, static_cast<u32>(labels.size()));
        Put32(lbl, 8 + b * 8, 4 + buckets * 8);
    }
    for (const auto& [name, index] : labels) {
        lbl.push_back(static_cast<u8>(name.size()));
        lbl.insert(lbl.end(), name.begin(), name.end());
        const size_t at = lbl.size();
        lbl.resize(at + 4);
        Put32(lbl, at, index);
    }
    std::vector<u8> txt(4 + messages.size() * 4);
    Put32(txt, 0, static_cast<u32>(messages.size()));
    for (size_t i = 0; i < messages.size(); ++i) {
        Put32(txt, 4 + i * 4, static_cast<u32>(txt.size()));
        txt.insert(txt.end(), messages[i].begin(), messages[i].end());
        txt.push_back(0);
    }
    std::vector<u8> out(0x20);
    std::memcpy(out.data(), "MsgStdBn", 8);
    out[8] = 0xFF;
    out[9] = 0xFE;
    out[12] = 0; // UTF-8
    Put16(out, 14, 2);
    for (const auto& [magic, body] : {std::pair{"LBL1", &lbl}, std::pair{"TXT2", &txt}}) {
        const size_t at = out.size();
        out.resize(at + 16);
        std::memcpy(out.data() + at, magic, 4);
        Put32(out, at + 4, static_cast<u32>(body->size()));
        out.insert(out.end(), body->begin(), body->end());
        out.resize((out.size() + 15) & ~size_t{15});
    }
    return out;
}

void TestMsbt() {
    std::printf("-- MSBT\n");
    Msbt::Options options;
    Msbt::File file;
    std::string error;
    // An ordinary file: every label its own text
    const auto plain = MakeMsbt({{"hello", 0}, {"world", 1}, {"again", 0}}, 1, {"Hello", "World"});
    Check(Msbt::Parse(plain, options, file, error) && file.texts.size() == 3 && file.texts.at("hello") == "Hello" &&
              file.texts.at("world") == "World" && file.texts.at("again") == "Hello",
          "an ordinary MSBT: three labels, shared text copied");
    // The bomb: 2000 labels on one 50 KB message is 100 MB of text
    std::vector<std::pair<std::string, u32>> many;
    for (int i = 0; i < 2000; ++i) many.emplace_back("l" + std::to_string(i), 0);
    const auto bomb = MakeMsbt(many, 1, {std::string(50000, 'x')});
    file = {};
    error.clear();
    const bool ok = Msbt::Parse(bomb, options, file, error);
    size_t total = 0;
    for (const auto& [k, v] : file.texts) total += v.size();
    Check(total <= 4 * 50010 + 4096, "2000 labels on one 50 KB message: " + std::to_string(total) + " bytes of text (" +
                                         (ok ? "parsed" : "refused: " + error) + "; FAIL = output of the file's size squared)");
    // The same label in every bucket: one label, decoded once
    const auto repeated = MakeMsbt({{"only", 0}}, 20000, {"text"});
    file = {};
    Check(Msbt::Parse(repeated, options, file, error) && file.texts.size() == 1 && file.texts.at("only") == "text",
          "one label in 20000 buckets: one text");
}

// ---- 5 ------------------------------------------------------------------------------------------
void TestHeaders() {
    std::printf("-- image headers larger than their data\n");
    std::vector<u8> dds(128, 0);
    std::memcpy(dds.data(), "DDS ", 4);
    Put32(dds, 12, 4096); // height
    Put32(dds, 16, 4096); // width
    std::memcpy(dds.data() + 84, "DXT5", 4);
    Image out;
    Check(!ModRuntime::DecodeDds(dds, out) && out.pixels.empty(), "a DDS header with no blocks (4096x4096 DXT5): refused, nothing allocated");
    // The same header with its blocks decodes
    std::vector<u8> full = dds;
    Put32(full, 12, 8);
    Put32(full, 16, 8);
    full.resize(128 + 4 * 16, 0xFF);
    out = {};
    Check(ModRuntime::DecodeDds(full, out) && out.w == 8 && out.h == 8, "an 8x8 DXT5 with its four blocks: decoded");

    // An XTX (DecodeSosXtx): a texture block saying 4096x4096 RGBA8 and a data block of 16 bytes
    std::vector<u8> xtx(0x10 + 0x24 + 0x70 + 0x24 + 16, 0);
    std::memcpy(xtx.data(), "DFvN", 4);
    Put32(xtx, 4, 0x10);
    size_t at = 0x10;
    std::memcpy(xtx.data() + at, "HBvN", 4);
    const u64 tex_size = 0x70, tex_off = 0x24, data_size = 16, data_off = 0x24;
    std::memcpy(xtx.data() + at + 8, &tex_size, 8);
    std::memcpy(xtx.data() + at + 16, &tex_off, 8);
    Put32(xtx, at + 24, 2);
    Put32(xtx, at + tex_off + 12, 4096);
    Put32(xtx, at + tex_off + 16, 4096);
    Put32(xtx, at + tex_off + 28, 0x25);
    at += tex_off + tex_size;
    std::memcpy(xtx.data() + at, "HBvN", 4);
    std::memcpy(xtx.data() + at + 8, &data_size, 8);
    std::memcpy(xtx.data() + at + 16, &data_off, 8);
    Put32(xtx, at + 24, 3);
    out = {};
    Check(!ModRuntime::DecodeSosXtx(xtx, out) && out.pixels.empty(), "an XTX saying 4096x4096 RGBA8 over 16 bytes: refused, nothing allocated");
    // 2x2 RGBA8 needs 16 bytes: decoded
    Put32(xtx, 0x10 + tex_off + 12, 2);
    Put32(xtx, 0x10 + tex_off + 16, 2);
    out = {};
    Check(ModRuntime::DecodeSosXtx(xtx, out) && out.w == 2 && out.h == 2, "a 2x2 RGBA8 XTX with its 16 bytes: decoded");
}

} // namespace

int main() {
    TestManifest();
    TestWideRect();
    TestDeepJson();
    TestMsbt();
    TestHeaders();
    std::printf("limits_test: %s (%d failure(s))\n", g_failures == 0 ? "OK" : "FAILED", g_failures);
    return g_failures == 0 ? 0 : 1;
}
