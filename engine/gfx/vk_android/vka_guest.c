// Direct ARM64 Vulkan imports for a build with a verified embedded shader bank.
// The Android loader owns dispatch; the VI surface is presented through the current game window.
#include "vka.h"
#include "vk_android.h"
#include <vulkan/vulkan_vi.h>
#include "../../include/pn_vk_backend.h"
#define guest_title_selected pn_vkb_guest_title   // crates/rt-vk-backend/src/present/guest_ext.rs
#include "game_profile.h"
#include <dlfcn.h>
#if defined(PN_HAS_RT_CONFIG) && PN_HAS_RT_CONFIG
#include "../../include/pn_engine_config.h"
#endif

static void *loader;
static PFN_vkGetInstanceProcAddr gipa;
static PFN_vkGetDeviceProcAddr real_gdpa;
static PFN_vkCreateInstance create_instance;
static PFN_vkEnumerateInstanceExtensionProperties enumerate_extensions;
static PFN_vkEnumerateInstanceVersion enumerate_instance_version;
static PFN_vkCreateGraphicsPipelines compile_pipelines __attribute__((used));  // read by the entry below

// KH2 draws on a 72 KiB nn::os fiber. A cold Android pipeline compile may use
// more stack than the entire fiber. All six Vulkan arguments are in x0-x5;
// use the same guarded host stack as the Metal backend, without copying them.
// Hades: every entry the guest gets for a call that can reach the driver's compiler, device creation or WSI runs on the big
// host stack (dm_bigstack_enter carries x0-x7) with the host's FPCR (vka_fpenv.h, as vka_gl.c's HOOK): the driver's compiler and the threads it starts at
// device creation must not inherit the game's flush-to-zero FPCR. Hades creates ~1,900 pipelines a minute on game threads.
#if defined(__aarch64__) && defined(__APPLE__)   // the desktop replay on macOS: the same entry in Mach-O assembly
#define GUEST_BIGSTACK(fn) extern const char fn##_bs[];                                              \
    __asm__(".text\n.p2align 2\n.private_extern _" #fn "_bs\n_" #fn "_bs:\n"                      \
            "    adrp x16, _" #fn "@PAGE\n    add x16, x16, _" #fn "@PAGEOFF\n    b _dm_bigstack_enter\n");
#elif defined(__aarch64__)
#define GUEST_BIGSTACK(fn) extern const char fn##_bs[];                                              \
    __asm__(".text\n.p2align 2\n.hidden " #fn "_bs\n" #fn "_bs:\n"                                  \
            "    adrp x16, " #fn "\n    add x16, x16, :lo12:" #fn "\n    b dm_bigstack_enter\n");
#else
// x86_64 desktop: no ARM64 guest or big stack gate, so the proc-name symbol is the function itself
#define GUEST_BIGSTACK(fn) extern const char fn##_bs[]; \
    __asm__(".hidden " #fn "_bs\n.set " #fn "_bs, " #fn "\n");
#endif
#define FP_IN uint64_t fp_ = vka_fp_enter(vka_fp_guest())
#define FP_OUT vka_fp_leave(fp_)
static VkResult fp_vkCreateGraphicsPipelines(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *out) __attribute__((used));
static VkResult fp_vkCreateGraphicsPipelines(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *out) {
    FP_IN; VkResult r = compile_pipelines(d, c, n, ci, NULL, out); FP_OUT; return r;
}
GUEST_BIGSTACK(fp_vkCreateGraphicsPipelines)
// The other calls the host FPCR matters for: (name, return, params, args)
#define GUEST_FP(X) \
    X(vkCreateShaderModule, VkResult, (VkDevice d, const VkShaderModuleCreateInfo *ci, const VkAllocationCallbacks *a, VkShaderModule *out), (d, ci, NULL, out)) \
    X(vkCreateComputePipelines, VkResult, (VkDevice d, VkPipelineCache c, uint32_t n, const VkComputePipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *out), (d, c, n, ci, NULL, out)) \
    X(vkDeviceWaitIdle, VkResult, (VkDevice d), (d)) \
    X(vkWaitForFences, VkResult, (VkDevice d, uint32_t n, const VkFence *f, VkBool32 all, uint64_t t), (d, n, f, all, t)) \
    X(vkEnumeratePhysicalDevices, VkResult, (VkInstance i, uint32_t *n, VkPhysicalDevice *out), (i, n, out)) \
    X(vkCreatePipelineCache, VkResult, (VkDevice d, const VkPipelineCacheCreateInfo *ci, const VkAllocationCallbacks *a, VkPipelineCache *out), (d, ci, NULL, out))
#define UNPAREN(...) __VA_ARGS__
#define FP_WRAP(f, ret, params, args) static PFN_##f fpreal_##f;                                     \
    static ret fp_##f params __attribute__((used));                                                   \
    static ret fp_##f params { FP_IN; ret r = fpreal_##f args; FP_OUT; return r; }                   \
    GUEST_BIGSTACK(fp_##f)
GUEST_FP(FP_WRAP)
#undef FP_WRAP
// Hades: submissions and queue waits hold their queue's lock (queue_lock below): the host's present copy may go on another queue than the
// present's (Hades presents on Turnip's queue family 1, which runs no commands), one the game may be submitting to from another thread
static pthread_mutex_t *queue_lock(VkQueue q);
static PFN_vkQueueSubmit fpreal_vkQueueSubmit; static PFN_vkQueueWaitIdle fpreal_vkQueueWaitIdle;
static VkResult fp_vkQueueSubmit(VkQueue q, uint32_t n, const VkSubmitInfo *s, VkFence f) __attribute__((used));
static VkResult fp_vkQueueSubmit(VkQueue q, uint32_t n, const VkSubmitInfo *s, VkFence f) {
    pthread_mutex_t *m = queue_lock(q); pthread_mutex_lock(m);
    FP_IN; VkResult r = fpreal_vkQueueSubmit(q, n, s, f); FP_OUT;
    pthread_mutex_unlock(m); return r;
}
GUEST_BIGSTACK(fp_vkQueueSubmit)
static VkResult fp_vkQueueWaitIdle(VkQueue q) __attribute__((used));
static VkResult fp_vkQueueWaitIdle(VkQueue q) {
    pthread_mutex_t *m = queue_lock(q); pthread_mutex_lock(m);
    FP_IN; VkResult r = fpreal_vkQueueWaitIdle(q); FP_OUT;
    pthread_mutex_unlock(m); return r;
}
GUEST_BIGSTACK(fp_vkQueueWaitIdle)
// vkCreateDevice also remembers the device's physical device: the swapchain wrapper checks the game's transform and alpha against the Android surface.
static PFN_vkCreateDevice fpreal_vkCreateDevice;
static VkPhysicalDevice last_physical; static VkDevice last_device;
static VkResult fp_vkCreateDevice(VkPhysicalDevice p, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *out) __attribute__((used));
static VkResult fp_vkCreateDevice(VkPhysicalDevice p, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *out) {
    FP_IN; VkResult r = fpreal_vkCreateDevice(p, ci, NULL, out); FP_OUT;
    VLOG("guest vkCreateDevice: %d (%u queue families, %u extensions)", r, ci ? ci->queueCreateInfoCount : 0, ci ? ci->enabledExtensionCount : 0);
    if (r == VK_SUCCESS) { last_physical = p; last_device = *out; }
    return r;
}
GUEST_BIGSTACK(fp_vkCreateDevice)
#define GUEST_WSI(X) X(vkQueuePresentKHR) X(vkCreateSwapchainKHR) X(vkDestroySwapchainKHR) X(vkDestroySurfaceKHR) X(vkAcquireNextImageKHR) \
    X(vkGetPhysicalDeviceSurfaceSupportKHR) X(vkGetPhysicalDeviceSurfaceCapabilitiesKHR) X(vkGetPhysicalDeviceSurfaceFormatsKHR) X(vkGetPhysicalDeviceSurfacePresentModesKHR) \
    X(vkGetSwapchainImagesKHR) X(vkGetDeviceQueue)
#define DECLARE(f) static PFN_##f real_##f;
GUEST_WSI(DECLARE)
#undef DECLARE
static pthread_once_t once = PTHREAD_ONCE_INIT;

// Hades: Hades' renderer passes a VkCommandBuffer to vkResetCommandPool (after its first frames; NVIDIA's driver ignores it, Turnip
// dereferences it as a pool: SIGSEGV). Pools and command buffers are tracked; a command buffer given as a pool is reset on its own, an unknown handle is ignored.
static void report_reset(uint64_t handle, bool buffer) {
    char msg[128];
    pn_vkb_guest_reset_log_line(handle, buffer, msg, sizeof msg);
    VLOG("%s", msg);
}
static void load_proxy(void);
static void open_loader(void) {
    loader = vka_driver_open();
    if (!loader) loader = dlopen("libvulkan.so", RTLD_NOW | RTLD_LOCAL);
    if (!loader) die("[RED] guest Vulkan: cannot open Android's Vulkan loader: %s", dlerror());
    gipa = (PFN_vkGetInstanceProcAddr)dlsym(loader, "vkGetInstanceProcAddr");
    create_instance = (PFN_vkCreateInstance)dlsym(loader, "vkCreateInstance");
    enumerate_extensions = (PFN_vkEnumerateInstanceExtensionProperties)dlsym(loader, "vkEnumerateInstanceExtensionProperties");
    compile_pipelines = (PFN_vkCreateGraphicsPipelines)dlsym(loader, "vkCreateGraphicsPipelines");
    if (!compile_pipelines) die("[RED] guest Vulkan: selected loader lacks vkCreateGraphicsPipelines");
    real_gdpa = (PFN_vkGetDeviceProcAddr)dlsym(loader, "vkGetDeviceProcAddr");
#define LOADFP(f, ret, params, args) fpreal_##f = (PFN_##f)dlsym(loader, #f); if (!fpreal_##f) die("[RED] guest Vulkan: selected loader lacks " #f);
    GUEST_FP(LOADFP)
    LOADFP(vkCreateDevice, , , )
    LOADFP(vkQueueSubmit, , , )
    LOADFP(vkQueueWaitIdle, , , )
#undef LOADFP
#define LOAD(f) real_##f = (PFN_##f)dlsym(loader, #f); if (!real_##f) die("[RED] guest Vulkan: selected loader lacks " #f);
    GUEST_WSI(LOAD)
#undef LOAD
    if (!gipa || !create_instance || !enumerate_extensions) die("[RED] guest Vulkan: selected loader lacks Vulkan instance dispatch");
    enumerate_instance_version = (PFN_vkEnumerateInstanceVersion)gipa(NULL, "vkEnumerateInstanceVersion");
    if (!pn_vkb_guest_load_commands(loader, dlsym, report_reset))
        die("[RED] guest Vulkan: selected loader lacks the command pool functions");
    load_proxy();
    VLOG("guest Vulkan: Android loader, mapping VI surfaces to the game window");
}

static VkResult enumerate(const char *layer, uint32_t *count, VkExtensionProperties *props) {
    VkResult r = enumerate_extensions(layer, count, props);
    if (props && (r == VK_SUCCESS || r == VK_INCOMPLETE)) pn_vkb_guest_extensions((PnVkbVkExtension *)props, *count);
    return r;
}

static VkResult create(const VkInstanceCreateInfo *in, const VkAllocationCallbacks *alloc, VkInstance *instance) {
    const char *local[8], **names = local;
    if (in->enabledExtensionCount > sizeof local / sizeof *local) {
        names = malloc((size_t)in->enabledExtensionCount * sizeof *names);
        if (!names) return VK_ERROR_OUT_OF_HOST_MEMORY;
    }
    for (uint32_t i = 0; i < in->enabledExtensionCount; ++i) names[i] = pn_vkb_guest_extension(in->ppEnabledExtensionNames[i]);
    VkInstanceCreateInfo ci = *in;
    ci.ppEnabledExtensionNames = names;
    PnVkbVkAppInfo app;
    uint32_t loader_api = VK_API_VERSION_1_0;
    FP_IN;
    if (!enumerate_instance_version || enumerate_instance_version(&loader_api) != VK_SUCCESS) loader_api = VK_API_VERSION_1_0;
    ci.pApplicationInfo = (const VkApplicationInfo *)pn_vkb_guest_app_info((const PnVkbVkAppInfo *)in->pApplicationInfo, loader_api, &app);
    VkResult r = create_instance(&ci, NULL, instance);
    if (r != VK_SUCCESS && ci.pApplicationInfo == (const VkApplicationInfo *)&app) {   // a driver that refuses the raised version: as the game asked
        ci.pApplicationInfo = in->pApplicationInfo;
        r = create_instance(&ci, NULL, instance);
    }
    FP_OUT;
    if (names != local) free(names);
    uint32_t gapi = in->pApplicationInfo ? in->pApplicationInfo->apiVersion : 0;
    uint32_t eapi = ci.pApplicationInfo ? ci.pApplicationInfo->apiVersion : 0;
    char msg[128];
    pn_vkb_guest_instance_log(r, gapi, eapi, msg, sizeof msg);
    VLOG("%s", msg);
    return r;
}

// Hades: the guest's swapchain outlives the Android window. On the Switch the VI layer never goes away, so a Switch game has no path for a lost
// surface: Hades given VK_ERROR_SURFACE_LOST_KHR after the Home button ... (see the game's README). The guest gets handles of the host's own:
//  - a surface (GSurf) whose Android surface is made again on the window Android gives back;
//  - a swapchain (GSwap) whose images are plain images of the host's (proxies). Each present copies the proxy into an image of the real Android
//    swapchain and presents that. The real swapchain is made again on a new window; while there is none, acquire and present wait (the game is
//    in the background, and the launcher has paused it) in 16 ms slices that never hold the window, so surfaceDestroyed is not held up.
// The guest has exactly the images it asked for (a guest may index its per-frame arrays with the image index) and gets them in turn; the real
// swapchain has as many where Android allows it, more where it does not (Android 15 and later: at least 4). Each present goes to the real image
// its acquire took; after a window change a present may copy into another real image (acquired by the host itself).
// The swap extent is in the same pre-transform buffer coordinates as the VI source crop (not the display size).
enum { GMAX = 8, WAIT_SLICE = 16000000 };
typedef struct GSurf { struct GSurf *next; VkInstance inst; VkSurfaceKHR real; uint64_t epoch; } GSurf;
typedef struct GSwap {
    struct GSwap *next; VkDevice dev; GSurf *surf; VkSwapchainCreateInfoKHR ci; uint32_t asked, want_min;
    VkSwapchainKHR real; uint64_t epoch; uint32_t nreal; VkImage img[GMAX]; VkSemaphore copied[GMAX], acq[GMAX]; uint32_t acq_at;
    uint32_t n; VkImage proxy[GMAX]; VkDeviceMemory mem[GMAX]; VkFence done[GMAX]; int busy[GMAX]; uint32_t waiters[GMAX], pending;
    uint32_t family; VkQueue cq; VkCommandPool pool; VkCommandBuffer cb[GMAX];
    uint32_t turn, real_of[GMAX];   // the guest's next image; the real image each guest image was acquired from
    uint64_t generation, acquired[GMAX];   // real swapchain generation per proxy, zero once presented
    uint32_t users, closing;
} GSwap;
static GSurf *surfaces; static GSwap *swaps;
static pthread_mutex_t present_mu = PTHREAD_MUTEX_INITIALIZER;   // the surface / swapchain lists and every real swapchain call but the acquire
static int crop_applied;  // reset on swapchain creation, even for a recycled native window
static PnVkbGuestCrop last_crop;
static uint64_t queue_handles[16]; static uint32_t queue_fams[16];
static pthread_mutex_t queue_mus[16] = {[0 ... 15] = PTHREAD_MUTEX_INITIALIZER}; static _Atomic unsigned nqueues;
static pthread_mutex_t other_queue_mu = PTHREAD_MUTEX_INITIALIZER;   // a queue not from vkGetDeviceQueue
static pthread_mutex_t *queue_lock(VkQueue q) {
    unsigned n = atomic_load(&nqueues);
    for (unsigned i = 0; i < n; i++) if (queue_handles[i] == (uint64_t)(uintptr_t)q) return &queue_mus[i];
    return &other_queue_mu;
}
#define PROXY_FNS(X) X(vkCreateImage) X(vkDestroyImage) X(vkGetImageMemoryRequirements) X(vkAllocateMemory) X(vkFreeMemory) X(vkBindImageMemory) \
    X(vkCreateCommandPool) X(vkDestroyCommandPool) X(vkAllocateCommandBuffers) X(vkBeginCommandBuffer) X(vkEndCommandBuffer) X(vkResetCommandBuffer) \
    X(vkCmdPipelineBarrier) X(vkCmdCopyImage) X(vkCreateSemaphore) X(vkDestroySemaphore) X(vkCreateFence) X(vkDestroyFence) X(vkResetFences) \
    X(vkGetPhysicalDeviceMemoryProperties) \
    X(vkGetPhysicalDeviceQueueFamilyProperties)
#define PX_DECL(f) static PFN_##f px_##f;
PROXY_FNS(PX_DECL)
#undef PX_DECL
static GSurf *surf_of(VkSurfaceKHR h) { for (GSurf *s = surfaces; s; s = s->next) if ((uint64_t)(uintptr_t)s == (uint64_t)h) return s; return NULL; }
static GSwap *swap_of(VkSwapchainKHR h) { for (GSwap *s = swaps; s; s = s->next) if ((uint64_t)(uintptr_t)s == (uint64_t)h) return s; return NULL; }
static uint64_t now_epoch(void) { uint64_t e; ANativeWindow *w = vka_guest_acquire_window(&e); if (!w) return 0; ANativeWindow_release(w); vka_guest_end_wsi(); return e; }

static VkResult surface(VkInstance instance, const VkViSurfaceCreateInfoNN *in, const VkAllocationCallbacks *alloc, VkSurfaceKHR *out) {
    if (!in || !pn_vkb_guest_vi_surface_valid((uint32_t)in->sType, (uint64_t)(uintptr_t)in->window, (uint32_t)in->flags, in->pNext)) return VK_ERROR_INITIALIZATION_FAILED;
    // vi::GetNativeWindow returns the guest's VI token, not an ANativeWindow pointer: the Android surface is made on the game window (surf_window)
    GSurf *s = calloc(1, sizeof *s);
    if (!s) return VK_ERROR_OUT_OF_HOST_MEMORY;
    s->inst = instance;
    pthread_mutex_lock(&present_mu);
    s->next = surfaces; surfaces = s;
    pthread_mutex_unlock(&present_mu);
    *out = (VkSurfaceKHR)(uintptr_t)s;
    VLOG("guest vkCreateViSurfaceNN: %d", VK_SUCCESS);
    return VK_SUCCESS;
}

// A query can wait on another swapchain. Pin its fence against reset and destruction while unlocked.
static pthread_cond_t copies_idle = PTHREAD_COND_INITIALIZER;
static uint64_t wait_slice(uint64_t start, uint64_t timeout) {
    return pn_vkb_guest_wait_slice(start, timeout, now_ns());
}
static VkResult copy_ready(GSwap *s, uint32_t i, uint64_t ns) {
    if (!s->busy[i]) return VK_SUCCESS;
    if (ns) {
        s->waiters[i]++;
        pthread_mutex_unlock(&present_mu);
    }
    VkResult r = fp_vkWaitForFences(s->dev, 1, &s->done[i], VK_TRUE, ns);
    if (ns == UINT64_MAX && r != VK_SUCCESS && r != VK_ERROR_DEVICE_LOST) r = fp_vkQueueWaitIdle(s->cq);  // teardown only
    if (ns) {
        pthread_mutex_lock(&present_mu);
        if (!--s->waiters[i]) pthread_cond_broadcast(&copies_idle);
    }
    if (r == VK_SUCCESS) s->busy[i] = 0;
    return r;
}
static VkResult swap_drop_real(GSwap *s) {
    s->epoch = 0;   // a pending retirement must never be acquired again
    for (s->pending = 0; s->pending < s->n; s->pending++) {
        VkResult r = copy_ready(s, s->pending, 0);
        if (r != VK_SUCCESS) return r;
    }
    for (uint32_t i = 0; i < GMAX; i++) s->img[i] = VK_NULL_HANDLE;   // the semaphores stay: a failed present still waits on its semaphore, and they serve the next swapchain
    if (s->real) real_vkDestroySwapchainKHR(s->dev, s->real, NULL);
    s->real = VK_NULL_HANDLE; s->nreal = 0;
    return VK_SUCCESS;
}
// Probe with the window held. After a blocking wait, recheck the window and the list from scratch.
static VkResult surf_window(GSurf *g, uint64_t start, uint64_t timeout) {
    uint64_t e; ANativeWindow *w;
retry:
    w = vka_guest_acquire_window(&e);
    if (!w) return VK_NOT_READY;
    for (GSwap *s = swaps; s; s = s->next) if (s->surf == g && s->real && s->epoch != e) {
        VkResult r = swap_drop_real(s);
        if (r == VK_SUCCESS) continue;
        ANativeWindow_release(w);
        vka_guest_end_wsi();
        uint64_t ns = wait_slice(start, timeout);
        if (r != VK_TIMEOUT || !ns) return r;
        r = copy_ready(s, s->pending, ns);
        if (r == VK_SUCCESS || r == VK_TIMEOUT) goto retry;
        return r;
    }
    if (g->real && g->epoch == e) { ANativeWindow_release(w); vka_guest_end_wsi(); return VK_SUCCESS; }
    if (g->real) real_vkDestroySurfaceKHR(g->inst, g->real, NULL);
    g->real = VK_NULL_HANDLE;
    PFN_vkCreateAndroidSurfaceKHR fn = (PFN_vkCreateAndroidSurfaceKHR)gipa(g->inst, "vkCreateAndroidSurfaceKHR");
    VkAndroidSurfaceCreateInfoKHR ci = {.sType = VK_STRUCTURE_TYPE_ANDROID_SURFACE_CREATE_INFO_KHR, .window = w};
    FP_IN; VkResult r = fn ? fn(g->inst, &ci, NULL, &g->real) : VK_ERROR_EXTENSION_NOT_PRESENT; FP_OUT;
    ANativeWindow_release(w); vka_guest_end_wsi();
    if (r != VK_SUCCESS) { g->real = VK_NULL_HANDLE; VRED("guest Vulkan: the Android surface on window %p: %d", (void *)w, r); return VK_NOT_READY; }
    static int n; if (n++ < 8) VLOG("guest surface: Android surface on window %p (window generation %llu)", (void *)w, (unsigned long long)e);
    g->epoch = e;
    return VK_SUCCESS;
}
static VkResult swap_window(GSwap *s, uint64_t start, uint64_t timeout) {
    VkResult status = surf_window(s->surf, start, timeout);
    if (status != VK_SUCCESS) return status;
    if (s->real && s->epoch == s->surf->epoch) return VK_SUCCESS;
    uint64_t e = s->surf->epoch;
    if (!vka_guest_begin_wsi(e)) return VK_NOT_READY;
    VkSwapchainCreateInfoKHR ci = s->ci;
    ci.surface = s->surf->real; ci.oldSwapchain = VK_NULL_HANDLE; ci.minImageCount = s->want_min;
    ci.imageUsage |= VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    uint32_t least = 1;   // the fewest images worth asking Android for
    if (last_physical) {   // Android lists IDENTITY / rotations and OPAQUE / INHERIT; a Switch game may ask for a transform or alpha the Android surface lacks
        VkSurfaceCapabilitiesKHR caps;
        if (real_vkGetPhysicalDeviceSurfaceCapabilitiesKHR(last_physical, ci.surface, &caps) == VK_SUCCESS) {
            pn_vkb_guest_swapchain_caps_adjust(caps.currentTransform, caps.supportedTransforms, caps.supportedCompositeAlpha,
                caps.minImageCount, s->asked, &ci.preTransform, &ci.compositeAlpha, &ci.minImageCount, &least);
            if (!(caps.supportedUsageFlags & VK_IMAGE_USAGE_TRANSFER_DST_BIT)) VRED("guest swapchain: the Android surface lists no transfer destination use (0x%x)", caps.supportedUsageFlags);
            static int told; if (told++ < 4) VLOG("guest surface caps: current %ux%u transform 0x%x (supported 0x%x), alpha 0x%x, images %u..%u", caps.currentExtent.width, caps.currentExtent.height,
                 caps.currentTransform, caps.supportedTransforms, caps.supportedCompositeAlpha, caps.minImageCount, caps.maxImageCount);
        }
    }
    FP_IN; VkResult r = real_vkCreateSwapchainKHR(s->dev, &ci, NULL, &s->real); FP_OUT;
    // The Switch gives exactly the images asked for. Android's WSI adds the compositor's undequeued buffers: ask for fewer until the count matches (crash with a 4th image, 2026-11-30)
    uint32_t n = 0;
    for (int tries = 0; r == VK_SUCCESS && tries < 4; tries++) {
        n = 0; real_vkGetSwapchainImagesKHR(s->dev, s->real, &n, NULL);
        VLOG("guest swapchain: %u images for minImageCount %u (game asked %u)", n, ci.minImageCount, s->asked);
        uint32_t want = pn_vkb_guest_swapchain_retry_min(ci.minImageCount, n, s->asked, least);
        if (!want) break;
        real_vkDestroySwapchainKHR(s->dev, s->real, NULL); s->real = VK_NULL_HANDLE;
        ci.minImageCount = want;
        FP_IN; r = real_vkCreateSwapchainKHR(s->dev, &ci, NULL, &s->real); FP_OUT;
    }
    if (r == VK_SUCCESS && (!n || n > GMAX)) { real_vkDestroySwapchainKHR(s->dev, s->real, NULL); r = VK_ERROR_INITIALIZATION_FAILED; }
    if (r == VK_SUCCESS) { s->nreal = n; real_vkGetSwapchainImagesKHR(s->dev, s->real, &s->nreal, s->img); }
    VkSemaphoreCreateInfo sci = {.sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO};
    for (uint32_t i = 0; r == VK_SUCCESS && i < s->nreal; i++) {
        if (!s->copied[i]) r = px_vkCreateSemaphore(s->dev, &sci, NULL, &s->copied[i]);
        if (r == VK_SUCCESS && !s->acq[i]) r = px_vkCreateSemaphore(s->dev, &sci, NULL, &s->acq[i]);
    }
    VLOG("guest vkCreateSwapchainKHR: %d (%ux%u, format %d, %u images, transform 0x%x, present mode %d; Android swapchain under the guest's)", r, ci.imageExtent.width, ci.imageExtent.height,
         ci.imageFormat, s->nreal, ci.preTransform, ci.presentMode);
    crop_applied = 0;  // WSI may reconfigure the producer, including on a failed replacement
    vka_guest_end_wsi();
    if (r != VK_SUCCESS) { if (s->real) swap_drop_real(s); s->real = VK_NULL_HANDLE; return VK_NOT_READY; }
    s->generation++;
    s->want_min = ci.minImageCount; s->epoch = e;
    if (s->nreal < s->n) VRED("guest swapchain: %u Android images for the guest's %u", s->nreal, s->n);
    else if (s->nreal > s->n) VLOG("guest swapchain: %u Android images for the guest's %u (the guest gets its own in turn)", s->nreal, s->n);
    return VK_SUCCESS;
}

static void swap_free(GSwap *s) {   // under present_mu
    s->closing = 1;
    while (s->users) pthread_cond_wait(&copies_idle, &present_mu);
    for (uint32_t i = 0; i < s->n; i++) {
        while (s->waiters[i]) pthread_cond_wait(&copies_idle, &present_mu);
        VkResult r = copy_ready(s, i, UINT64_MAX);
        if (r != VK_SUCCESS && r != VK_ERROR_DEVICE_LOST) {
            VRED("guest swapchain: cannot retire pending copies: %d", r);
            return;
        }
        s->busy[i] = 0;
    }
    swap_drop_real(s);
    for (uint32_t i = 0; i < GMAX; i++) {
        if (s->copied[i]) px_vkDestroySemaphore(s->dev, s->copied[i], NULL);
        if (s->acq[i]) px_vkDestroySemaphore(s->dev, s->acq[i], NULL);
    }
    for (uint32_t i = 0; i < s->n; i++) {
        if (s->done[i]) px_vkDestroyFence(s->dev, s->done[i], NULL);
        if (s->proxy[i]) px_vkDestroyImage(s->dev, s->proxy[i], NULL);
        if (s->mem[i]) px_vkFreeMemory(s->dev, s->mem[i], NULL);
    }
    if (s->pool) px_vkDestroyCommandPool(s->dev, s->pool, NULL);
    free(s);
}

static void guest_vkDestroySurfaceKHR(VkInstance i, VkSurfaceKHR h, const VkAllocationCallbacks *a) {
    pthread_mutex_lock(&present_mu);
    for (GSurf **p = &surfaces; *p; p = &(*p)->next) if ((uint64_t)(uintptr_t)*p == (uint64_t)h) {
        GSurf *g = *p; *p = g->next;
        static int n; if (n++ < 8) VLOG("guest vkDestroySurfaceKHR %p", (void *)g);
        if (g->real) real_vkDestroySurfaceKHR(i, g->real, NULL);
        free(g); break;
    }
    pthread_mutex_unlock(&present_mu);
}

static VkResult guest_vkCreateSwapchainKHR(VkDevice d, const VkSwapchainCreateInfoKHR *ci, const VkAllocationCallbacks *a, VkSwapchainKHR *out) {
    pthread_mutex_lock(&present_mu);
    GSurf *g = surf_of(ci->surface);
    VkResult vr = (VkResult)pn_vkb_guest_swapchain_valid(g != NULL, ci->minImageCount);
    GSwap *s = vr == VK_SUCCESS ? calloc(1, sizeof *s) : NULL;
    if (!s) { pthread_mutex_unlock(&present_mu); VRED("guest vkCreateSwapchainKHR: unknown surface or %u images", ci->minImageCount); return vr != VK_SUCCESS ? vr : VK_ERROR_OUT_OF_HOST_MEMORY; }
    s->dev = d; s->surf = g; s->ci = *ci; s->ci.pNext = NULL; s->ci.oldSwapchain = VK_NULL_HANDLE; s->ci.flags = 0;
    s->ci.imageSharingMode = VK_SHARING_MODE_EXCLUSIVE; s->ci.queueFamilyIndexCount = 0; s->ci.pQueueFamilyIndices = NULL;
    s->asked = s->want_min = s->n = ci->minImageCount;
    GSwap *old = swap_of(ci->oldSwapchain);
    if (old) s->want_min = old->want_min;   // its proxies remain valid until destruction
    // The guest's images: plain device-local images of the swapchain's format, size and use, which a copy reads at the present
    VkImageCreateInfo ii = {.sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = ci->imageFormat,
        .extent = {ci->imageExtent.width, ci->imageExtent.height, 1}, .mipLevels = 1, .arrayLayers = ci->imageArrayLayers ? ci->imageArrayLayers : 1,
        .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = ci->imageUsage | VK_IMAGE_USAGE_TRANSFER_SRC_BIT,
        .sharingMode = VK_SHARING_MODE_EXCLUSIVE, .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED};
    VkPhysicalDeviceMemoryProperties mp = {0};
    if (last_physical) px_vkGetPhysicalDeviceMemoryProperties(last_physical, &mp);
    VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
    VkResult r = VK_SUCCESS;
    for (uint32_t i = 0; r == VK_SUCCESS && i < s->n; i++) {
        r = px_vkCreateImage(d, &ii, NULL, &s->proxy[i]);
        if (r != VK_SUCCESS) break;
        VkMemoryRequirements mr; px_vkGetImageMemoryRequirements(d, s->proxy[i], &mr);
        uint32_t type = pn_vkb_guest_pick_mem_type(mr.memoryTypeBits, (const PnVkbMemType *)mp.memoryTypes, mp.memoryTypeCount);
        VkMemoryAllocateInfo ai = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = type};
        r = px_vkAllocateMemory(d, &ai, NULL, &s->mem[i]);
        if (r == VK_SUCCESS) r = px_vkBindImageMemory(d, s->proxy[i], s->mem[i], 0);
        if (r == VK_SUCCESS) r = px_vkCreateFence(d, &fci, NULL, &s->done[i]);
    }
    if (r != VK_SUCCESS) { VRED("guest swapchain: its images: %d", r); swap_free(s); pthread_mutex_unlock(&present_mu); return r; }
    if (old) swap_drop_real(old);
    s->next = swaps; swaps = s;
    if (swap_window(s, 0, 0) != VK_SUCCESS) VLOG("guest vkCreateSwapchainKHR: Android swapchain creation deferred");
    pthread_mutex_unlock(&present_mu);
    *out = (VkSwapchainKHR)(uintptr_t)s;
    return VK_SUCCESS;
}

static void guest_vkDestroySwapchainKHR(VkDevice d, VkSwapchainKHR h, const VkAllocationCallbacks *a) {
    pthread_mutex_lock(&present_mu);
    for (GSwap **p = &swaps; *p; p = &(*p)->next) if ((uint64_t)(uintptr_t)*p == (uint64_t)h) { GSwap *s = *p; *p = s->next; swap_free(s); break; }
    static int n; if (n++ < 8) VLOG("guest vkDestroySwapchainKHR %p", (void *)(uintptr_t)h);
    pthread_mutex_unlock(&present_mu);
}

static VkResult guest_vkGetSwapchainImagesKHR(VkDevice d, VkSwapchainKHR h, uint32_t *n, VkImage *out) {
    pthread_mutex_lock(&present_mu);
    GSwap *s = swap_of(h);
    VkResult r = VK_ERROR_SURFACE_LOST_KHR;
    if (s) r = pn_vkb_guest_copy_images(out, s->proxy, s->n, n);
    pthread_mutex_unlock(&present_mu);
    static int told; if (told++ < 6) VLOG("guest vkGetSwapchainImagesKHR %p: %d (%u)", (void *)(uintptr_t)h, r, *n);
    return r;
}

static void guest_vkGetDeviceQueue(VkDevice d, uint32_t family, uint32_t index, VkQueue *q) {
    real_vkGetDeviceQueue(d, family, index, q);
    pthread_mutex_lock(&present_mu);
    unsigned n = atomic_load(&nqueues);
    unsigned next = pn_vkb_guest_queue_register(queue_handles, queue_fams, n, 16, (uint64_t)(uintptr_t)*q, family);
    if (next > n) { atomic_store(&nqueues, next); VLOG("guest vkGetDeviceQueue: family %u queue %u", family, index); }
    pthread_mutex_unlock(&present_mu);
}

#define SURFACE_QUERY(name, params, args) static VkResult guest_##name params {                         \
    pthread_mutex_lock(&present_mu);                                                                       \
    GSurf *g = surf_of(s); VkResult r = VK_ERROR_SURFACE_LOST_KHR;                                         \
    if (g && surf_window(g, 0, UINT64_MAX) == VK_SUCCESS && vka_guest_begin_wsi(g->epoch)) { VkSurfaceKHR rs = g->real; r = real_##name args; vka_guest_end_wsi(); } \
    pthread_mutex_unlock(&present_mu); return r; }
SURFACE_QUERY(vkGetPhysicalDeviceSurfaceSupportKHR, (VkPhysicalDevice d, uint32_t queue, VkSurfaceKHR s, VkBool32 *out), (d, queue, rs, out))
// A guest may ask for the surface's minimum image count, yet size its per-frame arrays for 3 and index them with the acquired image index.
// Android 15 and later surfaces report a minimum of 4 (Qualcomm's driver and Turnip alike); image 3 then reads past those arrays. The guest's
// images are this file's own (GSwap, handed out in turn), so the guest is told a minimum of at most 3, what Android 13 reports
static VkResult guest_vkGetPhysicalDeviceSurfaceCapabilitiesKHR(VkPhysicalDevice d, VkSurfaceKHR s, VkSurfaceCapabilitiesKHR *out) {
    pthread_mutex_lock(&present_mu);
    GSurf *g = surf_of(s); VkResult r = VK_ERROR_SURFACE_LOST_KHR;
    if (g && surf_window(g, 0, UINT64_MAX) == VK_SUCCESS && vka_guest_begin_wsi(g->epoch)) { r = real_vkGetPhysicalDeviceSurfaceCapabilitiesKHR(d, g->real, out); vka_guest_end_wsi(); }
    pthread_mutex_unlock(&present_mu);
    if (r == VK_SUCCESS && out->minImageCount > 3) {
        static int told; if (!told++) VLOG("guest surface caps for the guest: images from 3 (Android %u)", out->minImageCount);
        out->minImageCount = pn_vkb_guest_cap_min_images(out->minImageCount);
    }
    return r;
}
SURFACE_QUERY(vkGetPhysicalDeviceSurfaceFormatsKHR, (VkPhysicalDevice d, VkSurfaceKHR s, uint32_t *n, VkSurfaceFormatKHR *out), (d, rs, n, out))
SURFACE_QUERY(vkGetPhysicalDeviceSurfacePresentModesKHR, (VkPhysicalDevice d, VkSurfaceKHR s, uint32_t *n, VkPresentModeKHR *out), (d, rs, n, out))
#undef SURFACE_QUERY

// Under present_mu except during waits and Android acquire. The proxy, retirement and WSI share one deadline.
static VkResult real_acquire(GSwap *s, uint64_t start, uint64_t timeout, VkSemaphore sem, VkFence f, uint32_t *idx, VkSemaphore *own) {
    VkResult status = swap_window(s, start, timeout);
    if (status != VK_SUCCESS) return status;
    if (!vka_guest_begin_wsi(s->epoch)) return VK_NOT_READY;
    uint64_t left = wait_slice(start, timeout);
    if (timeout && !left) {
        vka_guest_end_wsi();
        return VK_TIMEOUT;
    }
    if (own) *own = sem = s->acq[s->acq_at++ % s->nreal];
    VkSwapchainKHR real = s->real;
    pthread_mutex_unlock(&present_mu);
    FP_IN; VkResult r = real_vkAcquireNextImageKHR(s->dev, real, left, sem, f, idx); FP_OUT;
    vka_guest_end_wsi();
    pthread_mutex_lock(&present_mu);
    bool drop_real = false;
    VkResult out_r = (VkResult)pn_vkb_guest_acquire_result(r, &drop_real);
    if (drop_real) {
        static int n; if (n++ < 8) VLOG("guest swapchain: the Android acquire gave %d: made again on the next window", r);
        if (s->real == real) swap_drop_real(s);
    }
    return out_r;
}
static void wait_window(uint64_t ns) {
    struct timespec t = {0, ns};
    pthread_mutex_unlock(&present_mu);
    nanosleep(&t, NULL);
    pthread_mutex_lock(&present_mu);
}
static VkResult acquire_image(GSwap *s, uint32_t i, uint64_t start, uint64_t timeout, VkSemaphore sem, VkFence f, uint32_t *j, VkSemaphore *own) {
    VkResult r = VK_SUCCESS;
    s->users++;   // pin the swapchain while window, fence and driver waits release present_mu
    while (own && s->waiters[i]) pthread_cond_wait(&copies_idle, &present_mu);
    // Present can reuse the original index only on the very same Android swapchain.
    int same = own && s->acquired[i] == s->generation && s->epoch && s->epoch == now_epoch();
    while (!same && !s->closing) {
        r = own ? VK_SUCCESS : copy_ready(s, i, wait_slice(start, timeout));
        if (r == VK_SUCCESS && !s->closing) r = real_acquire(s, start, timeout, sem, f, j, own);
        if (r != VK_TIMEOUT && r != VK_NOT_READY) break;
        uint64_t left = wait_slice(start, timeout);
        if (!left) break;
        if (r == VK_NOT_READY && !s->closing) wait_window(left);
    }
    if (!--s->users && s->closing) pthread_cond_broadcast(&copies_idle);
    if (s->closing) return VK_ERROR_SURFACE_LOST_KHR;
    return r == VK_TIMEOUT || r == VK_NOT_READY ? (timeout ? VK_TIMEOUT : VK_NOT_READY) : r;
}
static VkResult guest_vkAcquireNextImageKHR(VkDevice d, VkSwapchainKHR h, uint64_t timeout, VkSemaphore sem, VkFence f, uint32_t *image) {
    uint64_t start = now_ns();
    pthread_mutex_lock(&present_mu);
    GSwap *s = swap_of(h);
    uint32_t j;
    VkResult r = s ? acquire_image(s, s->turn % s->n, start, timeout, sem, f, &j, NULL) : VK_ERROR_SURFACE_LOST_KHR;
    if (r == VK_SUCCESS) {
        uint32_t i = s->turn++ % s->n;
        s->real_of[i] = j;
        s->acquired[i] = s->generation;
        *image = i;
    }
    pthread_mutex_unlock(&present_mu);
    return r;
}

void dm_guest_frame_tick(void);
void dm_vi_layer_crop(int c[4]);
__attribute__((weak)) void peanuts_tick(void);
void dm_fps_lock_tick(void);
// Hades: frame times between the guest's presents, as the NVN path's summary: every 30 s one line with the window's p50 / p95 / max and the same
// over the whole run (0.25 ms bins up to 250 ms, longer frames in the last bin and in the max). Called under the present statistics lock
static void guest_frame_times(uint64_t t) {
    char msg[256];
    if (pn_vkb_guest_frame_time(t, msg, sizeof msg)) VLOG("%s", msg);
}

// Copy the guest's image i into real image j and submit it on q after the guest's waits (and the host's own acquire, own_acq); under present_mu
static VkResult copy_submit(GSwap *s, VkQueue q, uint32_t i, uint32_t j, const VkPresentInfoKHR *info, VkSemaphore own_acq, VkSemaphore *waits, VkPipelineStageFlags *stages) {
    if (!s->pool) {
        VkQueueFamilyProperties fp[16]; uint32_t nf = 16, fflags[16] = {0}, fam = UINT32_MAX;
        uint64_t picked_q = 0; unsigned nq = atomic_load(&nqueues);
        px_vkGetPhysicalDeviceQueueFamilyProperties(last_physical, &nf, fp);
        for (uint32_t k = 0; k < nf && k < 16; k++) fflags[k] = fp[k].queueFlags;
        if (!pn_vkb_guest_pick_copy_queue((uint64_t)(uintptr_t)q, queue_handles, queue_fams, nq < 16 ? nq : 16, fflags, nf < 16 ? nf : 16, &picked_q, &fam)) {
            VRED("guest present: no queue of the game's runs transfer commands (present queue %p)", (void *)q); return VK_ERROR_INITIALIZATION_FAILED;
        }
        VkQueue cq = (VkQueue)(uintptr_t)picked_q;
        s->cq = cq;
        VkCommandPoolCreateInfo pci = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, .queueFamilyIndex = fam};
        VkResult r = px_vkCreateCommandPool(s->dev, &pci, NULL, &s->pool);
        VkCommandBufferAllocateInfo ai = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = s->pool, .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount = s->n};
        if (r == VK_SUCCESS) r = px_vkAllocateCommandBuffers(s->dev, &ai, s->cb);
        if (r != VK_SUCCESS) { VRED("guest present: the copy's command buffers: %d", r); if (s->pool) px_vkDestroyCommandPool(s->dev, s->pool, NULL); s->pool = VK_NULL_HANDLE; return r; }
        s->family = fam;
    }
    VkCommandBuffer cb = s->cb[i];
    VkCommandBufferBeginInfo bi = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
    VkResult r = px_vkResetCommandBuffer(cb, 0);
    if (r == VK_SUCCESS) r = px_vkBeginCommandBuffer(cb, &bi);
    if (r != VK_SUCCESS) return r;
    pn_vkb_guest_record_proxy_copy(cb, (uint64_t)(uintptr_t)s->proxy[i], (uint64_t)(uintptr_t)s->img[j], s->ci.imageExtent.width, s->ci.imageExtent.height,
        (void (*)(void *, uint32_t, uint32_t, uint32_t, uint32_t, const void *, uint32_t, const void *, uint32_t, const void *))px_vkCmdPipelineBarrier,
        (void (*)(void *, uint64_t, int32_t, uint64_t, int32_t, uint32_t, const void *))px_vkCmdCopyImage);
    r = px_vkEndCommandBuffer(cb);
    if (r == VK_SUCCESS) r = px_vkResetFences(s->dev, 1, &s->done[i]);
    if (r != VK_SUCCESS) return r;
    uint32_t nw = pn_vkb_guest_fill_waits((const uint64_t *)info->pWaitSemaphores, info->waitSemaphoreCount, (uint64_t)(uintptr_t)own_acq, (uint64_t *)waits, stages);
    VkSubmitInfo si = {.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .waitSemaphoreCount = nw, .pWaitSemaphores = waits, .pWaitDstStageMask = stages,
        .commandBufferCount = 1, .pCommandBuffers = &cb, .signalSemaphoreCount = 1, .pSignalSemaphores = &s->copied[j]};
    r = fp_vkQueueSubmit(s->cq, 1, &si, s->done[i]);
    if (r == VK_SUCCESS) s->busy[i] = 1;
    return r;
}

static VkResult guest_vkQueuePresentKHR(VkQueue q, const VkPresentInfoKHR *info) {
    // Hades: the host's frame limit (game.tsv fps_limit, DM_FPS_LIMIT, the in-game panel; rt-horizon host_os/fps_lock/limit.rs) waits here on the game's
    // thread before the present, as nvnQueuePresentTexture does, and before the window is held (a wait must not hold off surfaceDestroyed)
    dm_fps_lock_tick();
    pthread_mutex_lock(&present_mu);
    GSwap *s = info->swapchainCount == 1 ? swap_of(info->pSwapchains[0]) : NULL;
    if (!s || info->pImageIndices[0] >= s->n) {
        pthread_mutex_unlock(&present_mu);
        VRED("guest vkQueuePresentKHR: %u swapchains (one known one is supported)", info->swapchainCount);
        if (info->pResults) for (uint32_t i = 0; i < info->swapchainCount; ++i) info->pResults[i] = VK_ERROR_SURFACE_LOST_KHR;
        return VK_ERROR_SURFACE_LOST_KHR;
    }
    VkSemaphore local[17], *waits = local;
    VkPipelineStageFlags masks[17], *stages = masks;
    uint32_t i = info->pImageIndices[0], j = s->real_of[i];
    VkSemaphore own = VK_NULL_HANDLE;
    VkResult r = VK_ERROR_VALIDATION_FAILED_EXT;
    if (!s->acquired[i] || s->busy[i]) goto done;
    if (info->waitSemaphoreCount > 16) {
        size_t bytes = pn_vkb_guest_present_waits_bytes(info->waitSemaphoreCount);
        if (!bytes || !(waits = malloc(bytes))) {
            r = VK_ERROR_OUT_OF_HOST_MEMORY;
            goto done;
        }
        stages = (VkPipelineStageFlags *)(waits + info->waitSemaphoreCount + 1);
    }
    r = acquire_image(s, i, 0, UINT64_MAX, VK_NULL_HANDLE, VK_NULL_HANDLE, &j, &own);
    if (r != VK_SUCCESS) goto done;
    ANativeWindow *win = vka_guest_begin_wsi(s->epoch);
    if (!win) {   // the window went since: the host's own acquire semaphore stays signalled, so its slot gets a new one
        if (own) for (uint32_t k = 0; k < GMAX; k++) if (s->acq[k] == own) {
            VkSemaphoreCreateInfo sci = {.sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO};
            if (px_vkCreateSemaphore(s->dev, &sci, NULL, &s->acq[k]) != VK_SUCCESS) s->acq[k] = VK_NULL_HANDLE;
        }
        swap_drop_real(s);   // dropped frame; the next acquire waits for the window
    } else {
        // The Android swapchain scales the queued source rectangle to the window. Do not redraw or resize the guest image
        int xywh[4]; dm_vi_layer_crop(xywh);
        PnVkbGuestCrop rect = pn_vkb_guest_crop(xywh, s->ci.imageExtent.width, s->ci.imageExtent.height);
        if (!crop_applied || memcmp(&rect, &last_crop, sizeof rect)) {
            int err = pn_vkb_guest_crop_set(win, &rect);
            if (err) VRED("guest VI buffer crop rejected: %d", err);
            else { last_crop = rect; crop_applied = 1; VLOG("guest VI source [%d,%d..%d,%d] on %ux%u (empty = full)", rect.left, rect.top, rect.right, rect.bottom, s->ci.imageExtent.width, s->ci.imageExtent.height); }
        }
        r = copy_submit(s, q, i, j, info, own, waits, stages);
        if (r == VK_SUCCESS) {
            VkPresentInfoKHR pi = {.sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, .waitSemaphoreCount = 1, .pWaitSemaphores = &s->copied[j],
                                   .swapchainCount = 1, .pSwapchains = &s->real, .pImageIndices = &j};
            FP_IN; r = real_vkQueuePresentKHR(q, &pi); FP_OUT;
        }
        vka_guest_end_wsi();
        static int presents; if (presents < 3 || (r != VK_SUCCESS && r != VK_SUBOPTIMAL_KHR)) { if (presents < 50) VLOG("guest vkQueuePresentKHR #%d: %d (guest image %u, Android image %u, %u waits, swapchain %p)", presents, r, i, j, info->waitSemaphoreCount, (void *)s); } presents++;
        bool drop_real = false, subopt = false;
        VkResult mapped = (VkResult)pn_vkb_guest_present_result(r, &drop_real, &subopt);
        if (drop_real) {
            static int n; if (n++ < 8) VLOG("guest swapchain: the Android present gave %d: made again on the next window", r);
            swap_drop_real(s);
        }
        if (subopt) { static int told; if (!told++) VLOG("guest vkQueuePresentKHR: SUBOPTIMAL reported to the game as SUCCESS (Android window transform/size differ)"); }
        r = mapped;
    }
done:
    if (r == VK_SUCCESS || s->busy[i]) s->acquired[i] = 0;
    if (waits != local) free(waits);
    pthread_mutex_unlock(&present_mu);
    if (info->pResults) info->pResults[0] = r;
    if (r == VK_SUCCESS) {
        static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
        pthread_mutex_lock(&mu);  // vka_fps_note normally has one present thread; Vulkan permits several queues.
        vka_fps_note(1, 0);
        guest_frame_times(now_ns());
        pthread_mutex_unlock(&mu);
        dm_guest_frame_tick();
        if (peanuts_tick) peanuts_tick();
    }
    return r;
}

// Hades: the guest's VkAllocationCallbacks never reach the driver. Hades passes its own allocator; Turnip then placed a command
// buffer over a live command pool's memory (vkResetCommandPool read a COMMAND_BUFFER object, SIGSEGV in libvulkan_freedreno.so, 2026-11-30).
// Every driver object is allocated by the driver itself. Create-shaped: (dispatchable, info, allocator, out); destroy-shaped: (dispatchable, handle, allocator).
static void load_proxy(void) {
    pn_vkb_guest_load_noalloc(loader, dlsym);
#define PX_LOAD(f) px_##f = (PFN_##f)dlsym(loader, #f); if (!px_##f) die("[RED] guest Vulkan: selected loader lacks " #f);
    PROXY_FNS(PX_LOAD)
#undef PX_LOAD
}

// Hades: the WSI entries, the instance and the VI surface run on the big host stack too (loader and driver code, deep on a fiber).
#define BS_WSI(f) GUEST_BIGSTACK(guest_##f)
GUEST_WSI(BS_WSI)
#undef BS_WSI
GUEST_BIGSTACK(create)
GUEST_BIGSTACK(surface)
// The entries above name these functions only from assembly: keep them (and their names) at -O2.
#define KEEP_WSI(f) (void *)guest_##f,
static void *const keep_bigstack_targets[] __attribute__((used)) = { GUEST_WSI(KEEP_WSI) (void *)create, (void *)surface };
#undef KEEP_WSI

int vka_guest_enabled(void) {
#if defined(PN_HAS_RT_CONFIG) && PN_HAS_RT_CONFIG
    return guest_title_selected(vka_rt_str(PnConfigStrId_GuestVulkan), DM_GAME_ID);
#endif
    return 0;
}

static void *real_instance_lookup(void *instance, const char *name) { return (void *)gipa(instance, name); }
static void *real_device_lookup(void *device, const char *name) { return real_gdpa ? (void *)real_gdpa(device, name) : NULL; }
static void open_loader_once(void) { pthread_once(&once, open_loader); }
static void *loader_sym(const char *name) { return dlsym(loader, name); }
static void register_guest_procs(void) {
    PnVkbGuestWrapped t = {
        (void *)create_bs, enumerate, (void *)surface_bs, (void *)fp_vkCreateGraphicsPipelines_bs,
        (void *)guest_vkQueuePresentKHR_bs, (void *)guest_vkCreateSwapchainKHR_bs, (void *)guest_vkDestroySwapchainKHR_bs, (void *)guest_vkDestroySurfaceKHR_bs, (void *)guest_vkAcquireNextImageKHR_bs,
        (void *)guest_vkGetPhysicalDeviceSurfaceSupportKHR_bs, (void *)guest_vkGetPhysicalDeviceSurfaceCapabilitiesKHR_bs, (void *)guest_vkGetPhysicalDeviceSurfaceFormatsKHR_bs, (void *)guest_vkGetPhysicalDeviceSurfacePresentModesKHR_bs,
        (void *)guest_vkGetSwapchainImagesKHR_bs, (void *)guest_vkGetDeviceQueue_bs,
        (void *)fp_vkCreateShaderModule_bs, (void *)fp_vkCreateComputePipelines_bs, (void *)fp_vkDeviceWaitIdle_bs, (void *)fp_vkWaitForFences_bs, (void *)fp_vkEnumeratePhysicalDevices_bs, (void *)fp_vkCreatePipelineCache_bs,
        (void *)fp_vkCreateDevice_bs, (void *)fp_vkQueueSubmit_bs, (void *)fp_vkQueueWaitIdle_bs,
        real_instance_lookup, real_device_lookup, open_loader_once, loader_sym,
    };
    pn_vkb_guest_proc_init(&t);
}
void *vka_guest_import(const char *name) {
    register_guest_procs();
    return pn_vkb_guest_import_resolve(name, vka_guest_enabled() != 0);
}
