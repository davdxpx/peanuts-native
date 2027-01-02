// SPDX-License-Identifier: GPL-3.0-only
// Android arm64, linked with rt-vk-backend. Record the replay's Vulkan calls
// without requiring a sparse-capable driver or a game.
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <vulkan/vulkan_core.h>
#include "pn_vk_backend.h"
typedef struct vks_img vks_img;
int vks_timeline(void);
int vks_buf_bind(VkBuffer buf, VkDeviceSize at, VkDeviceSize n, VkDeviceMemory mem, VkDeviceSize moff);
int vks_on(void);
int vks_va_take(uint64_t bytes);
void vks_va_give(uint64_t bytes);
uint64_t vks_va_free(void);
vks_img *vks_new(VkImage img, uint32_t type, uint32_t w, uint32_t h, uint32_t levels, uint32_t layers, uint32_t tw,
                 uint32_t th, uint32_t tiled);
int vks_tile(vks_img *s, uint32_t lv, uint32_t ly, uint32_t tx, uint32_t ty, int want);
int vks_tile_bound(vks_img *s, uint32_t lv, uint32_t ly, uint32_t tx, uint32_t ty);
uint32_t vks_tiled(const vks_img *s);
uint64_t vks_img_bytes(vks_img *s);
void vks_free(vks_img *s);
void vks_queue_locked(uint32_t *nw, VkSemaphore *ws, uint64_t *wv, VkPipelineStageFlags *wst);
void vks_stats(char *b, size_t n);
uint64_t vks_bytes_nolock(void);
enum { PAGE = 65536, MB = 1 << 20 };
static uint64_t signal_value, waited;
static int allocations, frees, reads;
static int timeout;
static int fail_submit, fail_bind, lost, batches;
static VkSparseImageMemoryRequirements req = {.formatProperties = {VK_IMAGE_ASPECT_COLOR_BIT, {128, 128, 1}, 0},
                                              .imageMipTailFirstLod = 1,
                                              .imageMipTailSize = PAGE + 8,
                                              .imageMipTailOffset = 8 * PAGE,
                                              .imageMipTailStride = 4 * PAGE};
PnVkbReplayDevice vka_replay_device(void) { return (PnVkbReplayDevice){0}; }
const struct PnEngineConfig *vka_rt_cfg(void) { return NULL; }
int vka_hung(void) { return lost; }
void vka_gpu_stuck(int r, const char *why) {
    assert(r == (timeout ? VK_TIMEOUT : VK_ERROR_DEVICE_LOST));
    lost = 1;
}
uint64_t vka_hang_ns(void) { return 42; }
void vka_mem_grew(uint64_t bytes) { assert(bytes == 64 * MB); }
void vkGetPhysicalDeviceProperties(VkPhysicalDevice d, VkPhysicalDeviceProperties *p) {
    p->limits.sparseAddressSpaceSize = 128 * MB;
    p->sparseProperties.residencyStandard2DBlockShape = 1;
    p->sparseProperties.residencyNonResidentStrict = 1;
}
void vkGetPhysicalDeviceFeatures(VkPhysicalDevice d, VkPhysicalDeviceFeatures *p) {
    p->sparseBinding = 1;
    p->sparseResidencyImage2D = 1;
}
void vkGetPhysicalDeviceQueueFamilyProperties(VkPhysicalDevice d, uint32_t *n, VkQueueFamilyProperties *p) {
    assert(*n == 1);
    p->queueFlags = VK_QUEUE_SPARSE_BINDING_BIT;
}
void vkGetImageSparseMemoryRequirements(VkDevice d, VkImage image, uint32_t *n, VkSparseImageMemoryRequirements *out) {
    *n = 1;
    if (out)
        *out = req;
}
VkResult vkCreateSemaphore(VkDevice d, const VkSemaphoreCreateInfo *i, const VkAllocationCallbacks *a,
                           VkSemaphore *out) {
    const VkSemaphoreTypeCreateInfo *ty = i->pNext;
    assert(i->sType == VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO &&
           ty->sType == VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO &&
           ty->semaphoreType == VK_SEMAPHORE_TYPE_TIMELINE);
    *out = (VkSemaphore)1;
    return VK_SUCCESS;
}
VkResult vkAllocateMemory(VkDevice d, const VkMemoryAllocateInfo *i, const VkAllocationCallbacks *a,
                          VkDeviceMemory *out) {
    assert(i->sType == VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO && i->allocationSize == 64 * MB &&
           i->memoryTypeIndex == 3);
    *out = (VkDeviceMemory)(uintptr_t)(2 + allocations++);
    return VK_SUCCESS;
}
VkResult vkGetSemaphoreCounterValue(VkDevice d, VkSemaphore sem, uint64_t *value) {
    assert(sem == (VkSemaphore)1);
    reads++;
    *value = signal_value;
    return VK_SUCCESS;
}
void vkFreeMemory(VkDevice d, VkDeviceMemory memory, const VkAllocationCallbacks *a) {
    assert(memory == (VkDeviceMemory)2);
    frees++;
}
VkResult vkWaitSemaphores(VkDevice d, const VkSemaphoreWaitInfo *w, uint64_t ns) {
    assert(w->sType == VK_STRUCTURE_TYPE_SEMAPHORE_WAIT_INFO && ns == 42 && w->semaphoreCount == 1);
    waited = *w->pValues;
    if (timeout) {
        // Submit a second image while the first image waits for retirement.
        uint32_t n = 0;
        VkSemaphore sem;
        uint64_t value;
        VkPipelineStageFlags stage;
        vks_queue_locked(&n, &sem, &value, &stage);
        assert(n == 1 && value == 5);
    }
    return timeout ? VK_TIMEOUT : VK_SUCCESS;
}
VkResult vkQueueSubmit(VkQueue q, uint32_t n, const VkSubmitInfo *s, VkFence f) {
    const VkTimelineSemaphoreSubmitInfo *t = s->pNext;
    assert(s->sType == VK_STRUCTURE_TYPE_SUBMIT_INFO && n == 1 && !s->commandBufferCount);
    assert(t->sType == VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO &&
           t->waitSemaphoreValueCount == !!signal_value);
    assert(!signal_value || *t->pWaitSemaphoreValues == signal_value);
    assert(*t->pSignalSemaphoreValues == signal_value + 1);
    if (fail_submit)
        return VK_ERROR_OUT_OF_HOST_MEMORY;
    signal_value++;
    return VK_SUCCESS;
}
VkResult vkQueueBindSparse(VkQueue q, uint32_t n, const VkBindSparseInfo *b, VkFence f) {
    const VkTimelineSemaphoreSubmitInfo *t = b->pNext;
    assert(n == 1 && b->sType == VK_STRUCTURE_TYPE_BIND_SPARSE_INFO);
    assert(*t->pWaitSemaphoreValues == signal_value && *t->pSignalSemaphoreValues == signal_value + 1);
    if (fail_bind)
        return fail_bind;
    assert(b->imageBindCount == 1 && b->pImageBinds->bindCount == 1);
    const VkSparseImageMemoryBind *x = b->pImageBinds->pBinds;
    assert(x->offset.x == 128 && x->extent.width == 2 && x->extent.height == 80 && x->subresource.arrayLayer == 1);
    if (!batches) {
        assert(x->memory && b->imageOpaqueBindCount == 1 && b->pImageOpaqueBinds->bindCount == 4);
        const VkSparseMemoryBind *tail = b->pImageOpaqueBinds->pBinds;
        assert(tail[3].resourceOffset == 13 * PAGE && tail[3].size == 8);
        assert(b->bufferBindCount == 1 && b->pBufferBinds->bindCount == 3);
        const VkSparseMemoryBind *spans = b->pBufferBinds->pBinds;
        assert(spans[0].resourceOffset == 0 && spans[0].size == PAGE && spans[0].memoryOffset == PAGE);
        assert(spans[1].resourceOffset == PAGE && spans[1].size == PAGE && !spans[1].memory);
        assert(spans[2].resourceOffset == 2 * PAGE && spans[2].size == PAGE && spans[2].memoryOffset == 3 * PAGE);
    } else if (timeout) {
        assert(x->memory && b->pImageBinds->image == (VkImage)7);
    } else {
        assert(!x->memory && !b->imageOpaqueBindCount && !b->bufferBindCount);
    }
    batches++;
    signal_value++;
    return VK_SUCCESS;
}
void *vka_fn(const char *name) {
#define ENTRY(f)                                                                                                       \
    if (!strcmp(name, #f))                                                                                             \
    return (void *)f
    ENTRY(vkGetPhysicalDeviceProperties);
    ENTRY(vkGetPhysicalDeviceFeatures);
    ENTRY(vkGetPhysicalDeviceQueueFamilyProperties);
    ENTRY(vkGetImageSparseMemoryRequirements);
    ENTRY(vkAllocateMemory);
    ENTRY(vkGetSemaphoreCounterValue);
    ENTRY(vkFreeMemory);
    ENTRY(vkCreateSemaphore);
    ENTRY(vkWaitSemaphores);
    ENTRY(vkQueueSubmit);
    ENTRY(vkQueueBindSparse);
    return NULL;
}
static void flush(uint64_t expect) {
    uint32_t n = 1;
    VkSemaphore ws[2] = {0};
    uint64_t values[2] = {0};
    VkPipelineStageFlags stages[2] = {0};
    vks_queue_locked(&n, ws, values, stages);
    assert(n == 1 + !!expect && values[1] == expect);
    if (expect)
        assert(ws[1] == (VkSemaphore)1 && stages[1] == VK_PIPELINE_STAGE_ALL_COMMANDS_BIT);
}
int main(void) {
#ifdef TEST_SPARSE_TIMEOUT
    timeout = 1;
#endif
    assert(vks_on() && vks_va_free() == 64 * MB);
    assert(vks_va_take(64 * MB) && !vks_va_take(1));
    vks_va_give(65 * MB);
    assert(vks_va_free() == 64 * MB);
    VkImage h = (VkImage)3;
    assert(!vks_new(h, 3, 130, 80, 2, 2, 64, 128, 1));
    vks_img *s = vks_new(h, 3, 130, 80, 2, 2, 128, 128, 1);
    assert(s && vks_tiled(s) == 1 && vks_img_bytes(s) == 4 * PAGE);
    assert(vks_tile_bound(s, 1, 0, 0, 0) && !vks_tile(s, 0, 1, 2, 0, 1));
    assert(vks_tile(s, 0, 1, 1, 0, 1));
    assert(!vks_tile(s, 0, 1, 1, 0, 0));
    assert(vks_tile(s, 0, 1, 1, 0, 1));
    assert(vks_buf_bind((VkBuffer)4, 0, 3 * PAGE, (VkDeviceMemory)5, PAGE));
    fail_submit = 1;
    flush(0);
    fail_submit = 0;
    fail_bind = VK_ERROR_OUT_OF_DEVICE_MEMORY;
    flush(0);
    // Replace the middle page after a failed submission.
    assert(vks_buf_bind((VkBuffer)4, PAGE, PAGE, NULL, 0));
    fail_bind = 0;
    flush(3);
    if (timeout) {
        assert(!vks_tile(s, 0, 1, 1, 0, 0));
        vks_img *other = vks_new((VkImage)7, 3, 130, 80, 1, 2, 128, 128, 1);
        assert(other && vks_tile(other, 0, 1, 1, 0, 1));
        vks_free(s);
        char stats[256];
        vks_stats(stats, sizeof stats);
        // Four tail pages, the cancelled unbind and the other image's page.
        assert(strstr(stats, "tiles 0.4 MiB bound"));
        assert(lost && waited == 3 && !frees);
        flush(0);
        return 0;
    }
    assert(!vks_tile(s, 0, 1, 1, 0, 0));
    flush(5);
    assert(vks_tile(s, 0, 1, 1, 0, 1));
    vks_free(s);
    flush(5);
    assert(waited == 5 && batches == 2 && vks_bytes_nolock() == 64 * MB);
    // Cancel a whole level spanning two blocks before its first submit.
    // Only one empty block of the same memory type should remain cached.
    s = vks_new(h, 3, 41 * 128, 25 * 128, 1, 1, 128, 128, 0);
    assert(s && vks_img_bytes(s) == 1025 * PAGE && vks_bytes_nolock() == 128 * MB);
    vks_free(s);
    flush(5);
    assert(reads == 1 && frees == 1 && vks_bytes_nolock() == 64 * MB);
    char out[256];
    vks_stats(out, sizeof out);
    puts(out);
    assert(strstr(out, "2 bind batches, 9 binds"));
    assert(vks_buf_bind((VkBuffer)4, 0, PAGE, NULL, 0));
    fail_bind = VK_ERROR_DEVICE_LOST;
    flush(5);
    assert(lost);
    flush(0);
    return 0;
}
void dm_thread_id_self(void) { __builtin_trap(); }
void dm_thread_native_wait(void) { __builtin_trap(); }
void dm_core_excl_set(void) { __builtin_trap(); }
void dm_thread_describe(void) { __builtin_trap(); }
void *dm_fontll_enter;
void *dm_fontll_leave;
void *dm_core_excl_release;
void dm_thread_core_excl_wait(void) { __builtin_trap(); }
void dm_module_base(void) { __builtin_trap(); }
void module_of(void) { __builtin_trap(); }
void module_sym(void) { __builtin_trap(); }
