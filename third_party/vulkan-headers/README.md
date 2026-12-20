# Vulkan headers

The C headers from Khronos's Vulkan-Headers, version 1.4.363 (`VK_HEADER_VERSION 363`), unmodified:

- `include/vulkan/vk_platform.h` and `vulkan_core.h`, the core API and its extensions;
- `include/vulkan/vulkan_vi.h`, for `VK_NN_vi_surface` (the Switch's window surface);
- `include/vk_video/*.h`, which `vulkan_core.h` includes.

They are used by the NVN to Vulkan replay on Android (`engine/gfx/vk_android`, through `vka.h`; the NDK's headers are 1.3.275 and lack `VK_EXT_map_memory_placed`), and by its direct Vulkan imports for games that render with Vulkan themselves (`vka_guest_ext.h`, which takes `vulkan_vi.h`). `app/host/CMakeLists.txt` puts `include/` on the host's include path. License: Apache-2.0 or MIT, your choice (`LICENSE.md`).
