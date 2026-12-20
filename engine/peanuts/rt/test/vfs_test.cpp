// PNRT: host test of the shim's VFS (shim/shim.cpp): a package path never leaves the folder it is resolved in. A "file:" or
// "romfs:" path with "..", an absolute step, a backslash or a NUL is refused, by the asset sources, by GetFileRelative /
// GetDirectoryRelative, by a host folder's GetFile / GetSubdirectory, by a layered RomFS and by a RomFS served through
// PnRtRomfs callbacks, while the plain paths still open.
// Usage: vfs_test <scratch dir>.
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>

#include "core/file_sys/vfs/vfs.h"
#include "core/mods/mod_sources.h"
#include "peanuts_rt.h"

namespace fs = std::filesystem;

namespace {

int g_failures = 0;
void Check(bool ok, const std::string& what) {
    std::printf("%s %s\n", ok ? "ok  " : "FAIL", what.c_str());
    g_failures += !ok;
}

// A provider over one host folder that, like a careless host, joins whatever path it is given.
struct Provider {
    fs::path root;
    std::string last_open;
    static int Open(void* u, const char* path, uint64_t* size) {
        auto& p = *static_cast<Provider*>(u);
        p.last_open = path;
        std::error_code ec;
        const fs::path full = p.root / path;
        if (!fs::is_regular_file(full, ec)) return -1;
        *size = fs::file_size(full, ec);
        return 1;
    }
    static int64_t Read(void*, int, uint64_t, void*, uint64_t) {
        return 0;
    }
    static void Close(void*, int) {}
    static int List(void* u, const char* path, void (*)(void*, const char*, int), void*) {
        auto& p = *static_cast<Provider*>(u);
        std::error_code ec;
        return fs::is_directory(p.root / path, ec) ? 1 : 0;
    }
};

} // namespace

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: vfs_test <scratch dir>\n");
        return 2;
    }
    const fs::path base = fs::absolute(argv[1]);
    fs::remove_all(base);
    const fs::path keys = base / "app/files/keys";
    const fs::path pkg = base / "app/files/companions/0100000000010000/pkg";
    fs::create_directories(keys);
    fs::create_directories(pkg / "dualscreen/art");
    std::ofstream(keys / "secret.txt") << "SECRET\n";
    std::ofstream(pkg / "dualscreen/a.png") << "PNG";
    std::ofstream(pkg / "dualscreen/art/b.png") << "PNG2";

    const auto load = FileSys::MakeSyntheticDir("load", {pkg});
    const auto ds = load->GetSubdirectory("pkg")->GetSubdirectory("dualscreen");
    const auto romfs_root = FileSys::OpenHostDirectory(base / "app/files/companions");
    Core::Mods::AssetSources src;
    src.Register({.prefix = "file", .open_dir = [ds] { return ds; }});
    src.Register({.prefix = "romfs", .open_dir = [romfs_root] { return romfs_root; }});

    std::string up;
    for (int i = 0; i < 30; ++i) up += "../";
    const std::string abs_rel = (keys / "secret.txt").relative_path().string();

    // The plain paths still open.
    Check(src.ReadAll("file:a.png").size() == 3, "file:a.png opens");
    Check(src.ReadAll("file:art/b.png").size() == 4, "file:art/b.png opens");
    Check(src.ReadAll("file:/art/b.png").size() == 4, "file:/art/b.png (leading slash) opens");
    Check(src.ReadAll("romfs:0100000000010000/pkg/dualscreen/a.png").size() == 3, "romfs: plain path opens");

    // Every way out is refused.
    for (const std::string& s :
         {std::string{"file:../../../../keys/secret.txt"}, std::string{"file:/../../../../keys/secret.txt"},
          std::string{"file:art/../../../../../keys/secret.txt"}, "file:" + up + abs_rel, "romfs:" + up + abs_rel,
          std::string{"romfs:0100000000010000/../../keys/secret.txt"}, std::string{"file:./a.png"},
          std::string{"file:art//b.png"}, std::string{"file:art\\b.png"}, std::string{"file:art/"}}) {
        Check(src.ReadAll(s).empty(), "refused " + s);
    }

    // The VFS calls themselves.
    const auto dsdir = FileSys::OpenHostDirectory(pkg / "dualscreen");
    Check(dsdir->GetFile("a.png") != nullptr, "GetFile a.png");
    Check(dsdir->GetSubdirectory("art") != nullptr, "GetSubdirectory art");
    Check(dsdir->GetFile("../dualscreen/a.png") == nullptr, "GetFile with a slash refused");
    Check(dsdir->GetFile((keys / "secret.txt").string()) == nullptr, "GetFile absolute refused");
    Check(dsdir->GetFile("..") == nullptr && dsdir->GetFile(".") == nullptr && dsdir->GetFile("") == nullptr,
          "GetFile '..', '.', '' refused");
    Check(dsdir->GetSubdirectory("..") == nullptr && dsdir->GetSubdirectory(".") == nullptr &&
              dsdir->GetSubdirectory("") == nullptr,
          "GetSubdirectory '..', '.', '' refused");
    Check(dsdir->GetSubdirectory(keys.string()) == nullptr, "GetSubdirectory absolute refused");
    Check(dsdir->GetFile(std::string_view{"a.png\0x", 7}) == nullptr, "GetFile with NUL refused");
    Check(dsdir->GetFile("art\\b.png") == nullptr, "GetFile with backslash refused");
    Check(dsdir->GetDirectoryRelative("art") != nullptr, "GetDirectoryRelative art");
    Check(dsdir->GetDirectoryRelative("art/") != nullptr, "GetDirectoryRelative art/");
    Check(dsdir->GetDirectoryRelative("..") == nullptr, "GetDirectoryRelative .. refused");
    Check(dsdir->GetDirectoryRelative("art/../..") == nullptr, "GetDirectoryRelative art/../.. refused");
    Check(dsdir->GetFileRelative("art/./b.png") == nullptr, "GetFileRelative art/./b.png refused");

    // A layered RomFS (mods' folders over the game's) refuses through every layer.
    const auto layered = FileSys::MakeLayeredDir({FileSys::OpenHostDirectory(pkg / "dualscreen/art"), dsdir});
    Check(layered->GetFile("b.png") != nullptr && layered->GetFile("a.png") != nullptr, "layered plain names open");
    Check(layered->GetFileRelative("../../../keys/secret.txt") == nullptr, "layered .. refused");
    Check(layered->GetSubdirectory("..") == nullptr, "layered GetSubdirectory .. refused");

    // A RomFS served by callbacks is never asked for a path that leaves it.
    Provider prov{.root = pkg / "dualscreen"};
    const PnRtRomfs cb{&prov, &Provider::Open, &Provider::Read, &Provider::Close, &Provider::List};
    const auto proot = FileSys::OpenProviderDirectory(cb);
    Check(proot->GetFileRelative("art/b.png") != nullptr, "provider art/b.png opens");
    prov.last_open.clear();
    Check(proot->GetFileRelative("../../../keys/secret.txt") == nullptr && prov.last_open.empty(),
          "provider .. refused before the callback");
    Check(proot->GetFile("../a.png") == nullptr && prov.last_open.empty(), "provider GetFile ../ refused before the callback");
    Check(proot->GetSubdirectory("..") == nullptr, "provider GetSubdirectory .. refused");

    fs::remove_all(base);
    std::printf("vfs_test: %s\n", g_failures == 0 ? "OK" : "FAILED");
    return g_failures == 0 ? 0 : 1;
}
