// SPDX-FileCopyrightText: Copyright 2026 Eden DSMod fork
// SPDX-License-Identifier: GPL-3.0-or-later

#pragma once

#include <optional>
#include <vector>

#include <nlohmann/json.hpp>

#include "common/logging.h"
#include "core/file_sys/vfs/vfs.h"

namespace Core::Mods {

inline constexpr size_t MaxPackageMetadataBytes = 4 * 1024 * 1024;
inline constexpr size_t MaxLoadPlanBytes = 1024 * 1024;
inline constexpr size_t MaxNativeModuleBytes = 64 * 1024 * 1024;

inline std::optional<std::vector<u8>> ReadPackageBytes(const FileSys::VirtualFile& file,
                                                       size_t limit) {
    if (!file) {
        return std::nullopt;
    }
    const auto size = file->GetSize();
    if (size == 0) {
        return std::nullopt;
    }
    if (size > limit) {
        // A package whose metadata is over the cap was dropped without a word: the game simply
        // showed "no dual-screen package". Say which file and by how much.
        LOG_WARNING(Core, "DSMod: {} is {} bytes, over the {} byte limit; the package is not loaded",
                    file->GetName(), size, limit);
        return std::nullopt;
    }
    std::vector<u8> bytes(size);
    if (file->Read(bytes.data(), size, 0) != size) {
        return std::nullopt;
    }
    return bytes;
}

// PNRT: package JSON nested deeper than this is refused. The parser's own depth count (its callback) is used, so brackets
// inside strings count for nothing; the runtime walks, copies and prints values recursively, and a few hundred thousand
// brackets in a 4 MiB file overflowed the stack there. A discarded value means invalid or too deep.
inline constexpr int MaxPackageJsonDepth = 512;
inline nlohmann::json ParsePackageJsonBytes(const std::vector<u8>& bytes) {
    bool too_deep = false;
    auto json = nlohmann::json::parse(
        bytes.begin(), bytes.end(),
        [&too_deep](int depth, nlohmann::json::parse_event_t, nlohmann::json&) {
            if (depth >= MaxPackageJsonDepth) { // depth counts from 0: refused past 512 levels
                too_deep = true;
                return false; // not kept: the deep part is never built
            }
            return true;
        },
        false);
    return too_deep ? nlohmann::json(nlohmann::json::value_t::discarded) : json;
}

inline std::optional<nlohmann::json> ReadPackageJson(const FileSys::VirtualFile& file,
                                                     size_t limit = MaxPackageMetadataBytes) {
    const auto bytes = ReadPackageBytes(file, limit);
    if (!bytes) {
        return std::nullopt;
    }
    auto json = ParsePackageJsonBytes(*bytes); // PNRT: depth-limited
    if (json.is_discarded()) {
        LOG_WARNING(Core, "DSMod: {} is not valid JSON; the package is not loaded", file->GetName());
        return std::nullopt;
    }
    return json;
}

} // namespace Core::Mods
