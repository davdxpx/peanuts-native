// Guest storage and images both ways: CPU region writes, linear and block-linear write-back, mirrored mips, CPU-written and flushed textures, texture readback, ReadTexels
#include "vka_tex_int.h"
#include "vka_block_linear_spv.h"   // the block-linear write-back shader (block_linear.comp)

// Linear textures the GPU wrote in this submission. Metal makes a linear texture on the pool buffer, so what the GPU renders there is in guest memory for the CPU to read
// (agl reads small linear render targets back on the CPU, such as a 1x1 R16F one in Donkey Kong Bananza's level); here the image is copied back into the storage
static vka_img **g_wb; static int g_nwb, g_wbcap;
// render-written mips of storage-backed 2D textures. Packing on the GPU keeps
// the pool bytes in queue order and makes them visible to guest CPU fence waiters.
void wb_queue_locked(vka_img *im) {
    if (im->wb_pending) return;
    if (g_nwb == g_wbcap) {
        int cap = g_wbcap ? 2 * g_wbcap : 32;
        vka_img **queue = realloc(g_wb, (size_t)cap * sizeof *queue);
        if (!queue) return;
        g_wb = queue;
        g_wbcap = cap;
    }
    im->wb_pending = 1;
    im->refs++;
    g_wb[g_nwb++] = im;
}

void wb_cancel_locked(vka_img *im) {
    if (!im->wb_pending) return;
    for (int i = 0; i < g_nwb; i++) {
        if (g_wb[i] != im) continue;
        // Leave the other writes in recording order. Forced eviction drops this reference.
        g_wb[i] = NULL;
        break;
    }
    im->wb_pending = 0;
    im->tiled_wb_levels = 0;
}

int tiled_wb_kind(const vka_img *im) {
    unsigned pf;
    int sparse;
    unsigned flags = im->d.flags;
    // (tracked as mode 0 tracks it: texture follow never adds or takes away a write-back, vka_tf_wb_tracked)
    return vka_tf_wb_tracked(im->track, im->tf, im->tf_key) && im->mem && im->samples == 1 && im->layers == 1
        && im->d.target == NVN_TEXTURE_TARGET_2D && im->w == im->d.width && im->h == im->d.height
        && im->f.kind < 3 && im->f.bw == 1 && im->f.bh == 1
        && im->f.bpb && !(im->f.bpb & (im->f.bpb - 1))
        && !(flags & (NVN_TEXTURE_FLAGS_LINEAR | NVN_TEXTURE_FLAGS_LINEAR_RENDER_TARGET
                      | NVN_TEXTURE_FLAGS_SPARSE | NVN_TEXTURE_FLAGS_COMPRESSIBLE | NVN_TEXTURE_FLAGS_IMAGE))
        && im->pgen && nvn_pool_live(im->pool, &pf, &sparse) == im->pgen
        && !sparse && !(pf & (NVN_MEMORY_POOL_FLAGS_CPU_NO_ACCESS | NVN_MEMORY_POOL_FLAGS_VIRTUAL));
}

static VkPipeline g_tiled_wb_pipe;
static VkPipelineLayout g_tiled_wb_layout;
static int tiled_wb_pipeline(void) {
    static int attempted;
    if (attempted) return g_tiled_wb_pipe != VK_NULL_HANDLE;
    attempted = 1;
    VkDescriptorSetLayoutBinding bindings[2] = {
        {0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, NULL},
        {1, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, NULL},
    };
    VkDescriptorSetLayoutCreateInfo di = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
        .flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_PUSH_DESCRIPTOR_BIT_KHR,
        .bindingCount = 2, .pBindings = bindings};
    VkDescriptorSetLayout set;
    if (vk.vkCreateDescriptorSetLayout(V.dev, &di, NULL, &set)) return 0;
    VkPushConstantRange push = {VK_SHADER_STAGE_COMPUTE_BIT, 0, 9 * sizeof(uint32_t)};
    VkPipelineLayoutCreateInfo li = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,
        .setLayoutCount = 1, .pSetLayouts = &set, .pushConstantRangeCount = 1, .pPushConstantRanges = &push};
    VkResult rc = vk.vkCreatePipelineLayout(V.dev, &li, NULL, &g_tiled_wb_layout);
    vk.vkDestroyDescriptorSetLayout(V.dev, set, NULL);
    if (rc) return 0;
    VkShaderModuleCreateInfo si = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
        .codeSize = sizeof SPV_BLOCK_LINEAR, .pCode = SPV_BLOCK_LINEAR};
    VkShaderModule module;
    rc = vk.vkCreateShaderModule(V.dev, &si, NULL, &module);
    if (rc) {
        vk.vkDestroyPipelineLayout(V.dev, g_tiled_wb_layout, NULL);
        g_tiled_wb_layout = VK_NULL_HANDLE;
        return 0;
    }
    VkComputePipelineCreateInfo ci = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
        .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                  .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = module, .pName = "main"},
        .layout = g_tiled_wb_layout};
    rc = vk.vkCreateComputePipelines(V.dev, VK_NULL_HANDLE, 1, &ci, NULL, &g_tiled_wb_pipe);
    vk.vkDestroyShaderModule(V.dev, module, NULL);
    if (rc) {
        g_tiled_wb_pipe = VK_NULL_HANDLE;
        vk.vkDestroyPipelineLayout(V.dev, g_tiled_wb_layout, NULL);
        g_tiled_wb_layout = VK_NULL_HANDLE;
    }
    return rc == VK_SUCCESS;
}

static int tiled_wb_record(VkCommandBuffer cb, vka_img *im, uint32_t levels) {
    if (!tiled_wb_kind(im) || !tiled_wb_pipeline()) return 0;
    VkDeviceSize align = V.props.limits.minStorageBufferOffsetAlignment;
    VkDeviceSize dst_off;
    VkBuffer dst;
    if (!vka_addr((uintptr_t)im->mem, im->L.size, &dst, &dst_off, NULL) || dst_off % 4) {
        static _Atomic unsigned misses;
        if (atomic_fetch_add(&misses, 1) < 8)
            VLOG("block-linear texture %ux%u format %#x: no placed storage at %p", im->w, im->h, im->d.format, im->mem);
        return 0;
    }
    VkDeviceSize dst_base = dst_off / align * align;
    VkDeviceSize dst_bytes = dst_off - dst_base + im->L.size;
    if (dst_bytes > V.props.limits.maxStorageBufferRange) return 0;

    VkBufferImageCopy copies[32];
    uint32_t geometry[32][9], count = 0;
    VkDeviceSize size = 0;
    for (uint32_t lv = 0; lv < im->levels && lv < 32; lv++) {
        if (!(levels & (UINT32_C(1) << lv))) continue;
        uint32_t row, rows, slices, bpb;
        uint64_t base;
        unsigned th, td;
        if (nvn_deswizzle_geom(&im->d, lv, 0, &row, &rows, &slices, &base, &th, &td, &bpb)
            || td || slices != 1 || bpb != im->f.bpb || base % 4) return 0;
        uint32_t gobs = nvn_tex_level_gobs(&im->d, lv);
        uint64_t bytes = (uint64_t)gobs * ((rows + (8u << th) - 1) >> (3 + th)) * (512u << th);
        if (!gobs || base + bytes > im->L.size
            || (bytes / 4 + 63) / 64 > V.props.limits.maxComputeWorkGroupCount[0]) return 0;
        uint32_t pitch = (row + 3) & ~3u;
        size = (size + 15) & ~(VkDeviceSize)15;
        copies[count] = (VkBufferImageCopy){size, pitch / bpb, 0,
            {VK_IMAGE_ASPECT_COLOR_BIT, lv, 0, 1}, {0, 0, 0}, {row / bpb, rows, 1}};
        uint32_t g[] = {size / 4, (dst_off - dst_base + base) / 4, row, pitch / 4, rows,
                        gobs, th, bytes / 4, nvn_gob_switch2};
        memcpy(geometry[count++], g, sizeof g);
        size += (VkDeviceSize)pitch * rows;
    }
    vka_span staging;
    if (!count || size > V.props.limits.maxStorageBufferRange
        || !vka_scratch(size, align > 16 ? align : 16, &staging)) return 0;
    for (uint32_t i = 0; i < count; i++) copies[i].bufferOffset += staging.off;

    vka_barrier(cb);
    vk.vkCmdCopyImageToBuffer(cb, im->img, VK_IMAGE_LAYOUT_GENERAL, staging.buf, count, copies);
    VkMemoryBarrier barrier = {VK_STRUCTURE_TYPE_MEMORY_BARRIER,
        .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_SHADER_READ_BIT};
    vk.vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,
                            0, 1, &barrier, 0, NULL, 0, NULL);
    VkDescriptorBufferInfo buffers[2] = {{staging.buf, staging.off, size}, {dst, dst_base, dst_bytes}};
    VkWriteDescriptorSet writes[2];
    for (uint32_t i = 0; i < 2; i++)
        writes[i] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstBinding = i,
            .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &buffers[i]};
    vk.vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, g_tiled_wb_pipe);
    vk.vkCmdPushDescriptorSetKHR(cb, VK_PIPELINE_BIND_POINT_COMPUTE, g_tiled_wb_layout, 0, 2, writes);
    for (uint32_t i = 0; i < count; i++) {
        vk.vkCmdPushConstants(cb, g_tiled_wb_layout, VK_SHADER_STAGE_COMPUTE_BIT, 0, sizeof geometry[i], geometry[i]);
        vk.vkCmdDispatch(cb, (geometry[i][7] + 63) / 64, 1, 1);
    }
    static _Atomic unsigned logs;
    unsigned n = atomic_fetch_add(&logs, 1);
    if (n < 16 || !(n & 255))
        VLOG("block-linear write-back #%u serial %llu %ux%u format %#x mips %#x at %p",
             n + 1, (unsigned long long)im->serial, im->w, im->h, im->d.format, levels, im->mem);
    return 1;
}

// LEGO CITY UNDERCOVER moves texture storage with GPU buffer copies (its heap defragmenter); a buffer -> texture copy's result was only in the VkImage, so the moved
// bytes were stale and the texture made at the new address was uploaded from them (half noise, half black). On the Switch a copy into a texture writes its storage: here the copy's source
// is packed into the level's block-linear storage by the compute shader of tiled_wb_record, recorded at the copy's place in the queue (a later copy out of the storage reads it right).
// Whole levels of a 2D texture (any layer, block-compressed or not) in a CPU-accessible, placed, non-sparse pool; returns 1 when the storage was written, 0 when it was left (the copy stands
// alone, as before). sbuf / soff: the copy's source in the placed memory, row: its row stride in bytes, span: the bytes it reads
int vka_tex_b2t_mirror(VkCommandBuffer cb, const vka_img *im, const tex_t *t, unsigned level, unsigned layer, const NVNcopyRegion *r, VkBuffer sbuf, VkDeviceSize soff, size_t row, size_t span) {
    static _Atomic int partial_log, skip_log;
    if (!VKA_ENV("DM_VK_B2T_MIRROR", 1)) return 0;
    // why a copy was not mirrored: the first 16 skips, each with its reason and the values it was decided on (LEGO CITY UNDERCOVER: textures still black after the mirror)
    #define B2T_SKIP(why, ...) do { if (atomic_fetch_add(&skip_log, 1) < 16) VLOG("buffer -> texture copy into serial %llu %ux%u format %#x level %u layer %u: not mirrored into its storage: " why, \
        (unsigned long long)(im ? im->serial : 0), im ? im->w : 0, im ? im->h : 0, t ? t->d.format : 0, level, layer, ##__VA_ARGS__); return 0; } while (0)
    if (!V.push_desc) B2T_SKIP("no push descriptors");
    if (!im || !t) B2T_SKIP("no image or texture");
    if (im->par) B2T_SKIP("a level child image");
    if (!t->mem || !t->pool) B2T_SKIP("no storage (mem %p pool %p)", (void *)t->mem, (const void *)t->pool);
    if (im->samples > 1 || im->f.kind >= 3) B2T_SKIP("samples %u, format kind %d", (unsigned)im->samples, (int)im->f.kind);
    unsigned flags = t->d.flags, pf = 0; int sparse = 0;
    if (flags & (NVN_TEXTURE_FLAGS_LINEAR | NVN_TEXTURE_FLAGS_LINEAR_RENDER_TARGET | NVN_TEXTURE_FLAGS_SPARSE | NVN_TEXTURE_FLAGS_COMPRESSIBLE | NVN_TEXTURE_FLAGS_IMAGE)) B2T_SKIP("texture flags %#x", flags);
    if (t->d.target != NVN_TEXTURE_TARGET_2D && t->d.target != NVN_TEXTURE_TARGET_2D_ARRAY && t->d.target != NVN_TEXTURE_TARGET_CUBEMAP && t->d.target != NVN_TEXTURE_TARGET_CUBEMAP_ARRAY) B2T_SKIP("target %d", (int)t->d.target);   // a cube map is layered 2D (nvn_deswizzle_geom gives each face its base)
    if (level >= t->d.levels) B2T_SKIP("level %u of %u", level, (unsigned)t->d.levels);
    { uint64_t live = im->pgen ? nvn_pool_live(im->pool, &pf, &sparse) : 0;
      if (!im->pgen || live != im->pgen || sparse || (pf & (NVN_MEMORY_POOL_FLAGS_CPU_NO_ACCESS | NVN_MEMORY_POOL_FLAGS_VIRTUAL))) B2T_SKIP("pool: image pgen %llu live %llu sparse %d pool flags %#x", (unsigned long long)im->pgen, (unsigned long long)live, sparse, pf); }
    uint32_t row_bytes, rows, slices, bpb; uint64_t base; unsigned th, td;
    int grc = nvn_deswizzle_geom(&t->d, level, layer, &row_bytes, &rows, &slices, &base, &th, &td, &bpb);
    if (grc || td || slices != 1 || bpb != im->f.bpb || base % 4 || !bpb) B2T_SKIP("geometry: rc %d td %u slices %u bpb %u (image %u) base %#llx", grc, td, slices, bpb, (unsigned)im->f.bpb, (unsigned long long)base);
    int bw = im->f.bw ? im->f.bw : 1, bh = im->f.bh ? im->f.bh : 1;
    uint32_t wb = (uint32_t)((r->width + bw - 1) / bw) * bpb, hb = (uint32_t)((r->height + bh - 1) / bh);
    if (r->xoffset || r->yoffset || wb != row_bytes || hb != rows) {   // a part of the level: the shader packs whole levels only
        if (atomic_fetch_add(&partial_log, 1) < 16) VLOG("buffer -> texture copy into serial %llu %ux%u format %#x level %u layer %u: a part of the level, not mirrored: region %d,%d %dx%d (%u x %u blocks bytes/rows), the level %u bytes x %u rows, block %dx%d",
                                                           (unsigned long long)im->serial, im->w, im->h, t->d.format, level, layer, r->xoffset, r->yoffset, r->width, r->height, wb, hb, row_bytes, rows, bw, bh);
        return 0;
    }
    uint32_t gobs = nvn_tex_level_gobs(&t->d, level);
    uint64_t bytes = (uint64_t)gobs * ((rows + (8u << th) - 1) >> (3 + th)) * (512u << th), groups = (bytes / 4 + 63) / 64;
    if (!gobs) B2T_SKIP("no GOBs");
    if (row % 4 || row < row_bytes || row_bytes % 4 || soff % 4) B2T_SKIP("source: row %zu (level row %u), source offset %#llx", row, row_bytes, (unsigned long long)soff);
    if (base + bytes > t->L.size) B2T_SKIP("level storage %#llx + %#llx beyond the texture's %#llx", (unsigned long long)base, (unsigned long long)bytes, (unsigned long long)t->L.size);
    if (groups > V.props.limits.maxComputeWorkGroupCount[0]) B2T_SKIP("%llu workgroups, limit %u", (unsigned long long)groups, V.props.limits.maxComputeWorkGroupCount[0]);
    if (!tiled_wb_pipeline()) B2T_SKIP("the block-linear pipeline was not made");
    VkDeviceSize align = V.props.limits.minStorageBufferOffsetAlignment, dst_off = 0, so = soff; VkBuffer dst;
    if (!vka_addr((uintptr_t)t->mem + base, bytes, &dst, &dst_off, NULL)) B2T_SKIP("the level storage %p + %#llx (%#llx bytes) is not in placed guest RAM", (void *)t->mem, (unsigned long long)base, (unsigned long long)bytes);   // the level alone, not all of the texture: what a lazily placed pool has placed in one piece
    if (dst_off % 4) B2T_SKIP("storage offset %#llx not 4-byte aligned", (unsigned long long)dst_off);
    VkDeviceSize dst_base = dst_off / align * align, dst_bytes = dst_off - dst_base + bytes, src_base = so / align * align, src_bytes = so - src_base + span;
    if (dst_bytes > V.props.limits.maxStorageBufferRange || src_bytes > V.props.limits.maxStorageBufferRange) B2T_SKIP("storage range %#llx / source range %#llx over the limit %#x", (unsigned long long)dst_bytes, (unsigned long long)src_bytes, V.props.limits.maxStorageBufferRange);
    #undef B2T_SKIP
    vka_barrier(cb);   // the source: written by the transfers before it; the storage: read by the copies before it
    VkDescriptorBufferInfo buffers[2] = {{sbuf, src_base, src_bytes}, {dst, dst_base, dst_bytes}};
    VkWriteDescriptorSet writes[2];
    for (uint32_t i = 0; i < 2; i++)
        writes[i] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstBinding = i, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &buffers[i]};
    uint32_t g[] = {(uint32_t)((so - src_base) / 4), (uint32_t)((dst_off - dst_base) / 4), row_bytes, (uint32_t)(row / 4), rows, gobs, th, (uint32_t)(bytes / 4), (uint32_t)nvn_gob_switch2};
    vk.vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, g_tiled_wb_pipe);
    vk.vkCmdPushDescriptorSetKHR(cb, VK_PIPELINE_BIND_POINT_COMPUTE, g_tiled_wb_layout, 0, 2, writes);
    vk.vkCmdPushConstants(cb, g_tiled_wb_layout, VK_SHADER_STAGE_COMPUTE_BIT, 0, sizeof g, g);
    vk.vkCmdDispatch(cb, (uint32_t)groups, 1, 1);
    // recorded between the game's dispatches (copy_bt), so their last compute push is no longer what is bound (another layout disturbs set 0): the next
    // dispatch pushes again (vka_draw.c push_same), as after nf_pass and the NaN scan. Without it a dispatch with the same descriptors as the one before the copy
    // ran with this pass's two storage buffers bound
    vka_dyn_invalidate();
    vka_barrier(cb);   // later copies and reads of the storage see it
    vka_tex_gw_opaque((uint64_t)(uintptr_t)t->mem + base, bytes);   // other images over the range are uploaded again once the write is done (the copy's own image is gpu_owned: it keeps its content)
    static _Atomic unsigned logs; unsigned n = atomic_fetch_add(&logs, 1);
    if (n < 8 || !(n & 1023)) VLOG("buffer -> texture copy #%u into serial %llu %ux%u format %#x level %u layer %u: mirrored into its block-linear storage %p+%#llx (%#llx bytes)", n + 1, (unsigned long long)im->serial, im->w, im->h,
                                   im->d.format, level, layer, (void *)t->mem, (unsigned long long)base, (unsigned long long)bytes);
    return 1;
}
void vka_tex_writeback(VkCommandBuffer cb) {
    pthread_mutex_lock(&g_tmu);
    int any = 0;
    for (int i = 0; i < g_nwb; i++) {
        vka_img *im = g_wb[i];
        if (!im) continue;   // cancelled (wb_cancel_locked); block-linear mips are packed by tiled_wb_record
        im->wb_pending = 0;
        if (im->tiled_wb_levels) {
            if (tiled_wb_record(cb, im, im->tiled_wb_levels)) any = 0;   // its compute pass wrote guest storage: a later linear copy-back takes its own barrier
            else VRED_ONCE("block-linear texture serial %llu %ux%u format %#x: rendered mips %#x not written back into its storage: the CPU reads what it held",
                           (unsigned long long)im->serial, im->w, im->h, im->d.format, im->tiled_wb_levels);
            im->tiled_wb_levels = 0;
            unref_locked(im);
            continue;
        }
        uint32_t bpb = im->f.bpb, h = im->h; size_t row = nvn_tex_linear_stride(&im->d, &im->L, (size_t)im->w * bpb);   // the pitch the layout and the upload use
        // The copy needs the storage in one buffer per region, and a row must not be split: a pool placed by parts, a part joined or given back, or any other split of the run leaves the
        // storage in several segments. Ask per contiguous run of rows (vka_addr_run answers for the segment that holds the address) and copy each run into its own buffer: a run that
        // ends inside a row, or a row not in placed memory at all, is the only case left to refuse.
        size_t align = bpb % 4 ? 4 * (size_t)bpb : bpb;
        VkBufferImageCopy cs[8]; VkBuffer cbuf[8]; int nrun = 0, bad = (im->pgen && nvn_pool_live(im->pool, NULL, NULL) != im->pgen) || row % bpb || row < (size_t)im->w * bpb;   // (a row shorter than the copy's would overlap the next)
        for (int r = 0; r < (int)h && !bad; ) {
            VkBuffer b = VK_NULL_HANDLE; VkDeviceSize o = 0;
            uint64_t got = vka_addr_run((uint64_t)(uintptr_t)im->mem + (uint64_t)r * row, (uint64_t)row * (h - (uint32_t)r), &b, &o);
            uint64_t rows = got / row;
            if (!got || !rows || !b || o % align) { bad = 1; break; }
            if (rows > h - (uint32_t)r) rows = h - (uint32_t)r;
            if (nrun == (int)(sizeof cs / sizeof *cs)) { bad = 1; break; }
            cs[nrun] = (VkBufferImageCopy){o, (uint32_t)(row / bpb), (uint32_t)rows, {im->aspect, 0, 0, 1}, {0, (int32_t)r, 0}, {im->w, (uint32_t)rows, 1}};
            cbuf[nrun++] = b; r += (int)rows;
        }
        if (bad) { char segs[160]; vka_mem_describe((uint64_t)(uintptr_t)im->mem, segs, sizeof segs);
            VRED_ONCE("linear texture serial %llu (format %#x, row %zu): cannot be copied back into its storage (%s): the CPU reads what it held", (unsigned long long)im->serial, im->d.format, row, segs);
            unref_locked(im); continue; }
        if (!any) { vka_barrier(cb); any = 1; }
        for (int k = 0; k < nrun; k++) vk.vkCmdCopyImageToBuffer(cb, im->img, VK_IMAGE_LAYOUT_GENERAL, cbuf[k], 1, &cs[k]);
        im->wb_fence = vka_fence_last();   // (the submission this copy is recorded in, as vka_img_written's last_fence: vka_wbfollow.h)
        static _Atomic int n; if (atomic_fetch_add(&n, 1) < 4) VLOG("linear texture serial %llu %ux%u format %#x: the GPU's content copied back into its storage", (unsigned long long)im->serial, im->w, h, im->d.format);
        unref_locked(im);
    }
    g_nwb = 0;
    pthread_mutex_unlock(&g_tmu);
}
// Texture follow's counters (vka_texfollow.h VKA_TF_*), cumulative: the frame table's @tf_* columns (nvn_present.c) and the line below
_Static_assert(VKA_TF_N == NVN_TF_N, "nvn_obj.h NVN_TF_N counts the VKA_TF_* decisions");
void nvn_tex_follow_counts(uint64_t *c) { pthread_mutex_lock(&g_tmu); memcpy(c, g_tf_n, sizeof g_tf_n); pthread_mutex_unlock(&g_tmu); }
// One line per summary window (nvn_present.c tsummary) while the rule is on or a profile key is: the decisions per frame, with the costs they bring (the dirty tracker's write
// faults and mprotect work, upload bytes), so the A/B arms (a key in force, DM_VK_TEX_FOLLOW=2 with the key ignored) compare line by line
void vka_tex_follow_line(unsigned long long frame) {
    int m = nvn_tex_follow(), kf = DM_GAME_TEX_FLUSH_UPLOAD != 0, kd = DM_GAME_TEX_DIRTY_UPLOAD != 0;
    if (!m && !kf && !kd) return;
    static uint64_t pc[VKA_TF_N], pfa, pmc, pmp, pmn, pub, pfm; static unsigned long long pf;
    uint64_t c[VKA_TF_N], fa, pr, mc, mp, mn, ub = gpb_upload_bytes(), fl = 0, fm = 0; int ngw, ntrk = 0, ntf = 0;
    nvn_dirty_stats(&fa, &pr); nvn_dirty_mp_stats(&mc, &mp, &mn); nvn_ft_stats(&fl, &fm);
    pthread_mutex_lock(&g_tmu);
    memcpy(c, g_tf_n, sizeof c); ngw = g_tfgw.n;
    for (int i = 0; i < g_nlive; i++) if (g_live[i]->track && !g_live[i]->gpu_owned) { ntrk++; ntf += g_live[i]->tf; }
    pthread_mutex_unlock(&g_tmu);
    if (pf && frame > pf) {
        double nf = (double)(frame - pf);
        #define D(i) ((c[i] - pc[i]) / nf)
        VLOG("texture follow up to frame %llu: mode %d (profile keys flush %d dirty %d, in force %d / %d); per frame: first uses tracked %.2f by a key, %.2f by the rule (%.2f empty), declined over GPU content %.2f; "
            "flushes marked %.2f (registered %llu; rule: before first use %.2f, after %.2f, declined %.2f); rule re-uploads %.2f, declined after a GPU write %.2f; write faults %.1f, mprotect calls %.1f pages %.1f ms %.3f; uploads %.2f MB; "
            "tracked images %d (%d by the rule), GPU-written ranges %d",
            frame, m, kf, kd, vka_tf_key(m, kf), vka_tf_key(m, kd), D(VKA_TF_FIRST_KEY), D(VKA_TF_FIRST), D(VKA_TF_FIRST_EMPTY), D(VKA_TF_FIRST_GPU),
            (fm - pfm) / nf, (unsigned long long)fl, D(VKA_TF_FLUSH_NEW), D(VKA_TF_FLUSH_REDO), D(VKA_TF_FLUSH_GPU), D(VKA_TF_REUP), D(VKA_TF_SKIP_GPU),
            (fa - pfa) / nf, (mc - pmc) / nf, (mp - pmp) / nf, (mn - pmn) / 1e6 / nf, (ub - pub) / 1048576.0 / nf, ntrk, ntf, ngw);
        #undef D
    }
    memcpy(pc, c, sizeof pc); pfa = fa; pmc = mc; pmp = mp; pmn = mn; pub = ub; pfm = fm; pf = frame;
}
unsigned gpb_cpu_tex_count(void) {   // live images whose content follows their storage
    pthread_mutex_lock(&g_tmu); unsigned n = 0; for (int i = 0; i < g_nlive; i++) n += g_live[i]->track && !g_live[i]->gpu_owned; pthread_mutex_unlock(&g_tmu); return n;
}
// The CPU wrote the texture's storage: uploaded at its first use, or again at the next submission unless the GPU has written it since (then the GPU's content wins)
// the queue holds the images, not their serials. im->serial is the serial of the texture an image was made for; once the game finalized that
// texture (gpb_tex_release: map_del) an image taken over by a newer texture of the same storage was not found by it, its entry was skipped with cpu_dirty left set, and
// redo_add_locked refused it from then on: no CPU write reached it again. An entry is no reference: unref_locked takes an image out (redo_forget_locked) before it is freed,
// on every path (release, eviction, a finalized pool), and cpu_dirty says whether an image is in the queue at all
static vka_img **g_redo; static int g_nredo, g_redocap;
static void redo_add_locked(vka_img *im) {   // (g_tmu held) its guest storage holds a write the next prepare must read again
    if (im && im->par) im = im->par;   // (a level child's storage is its parent's: the parent is uploaded)
    if (!im || im->gpu_owned || im->cpu_dirty) return;
    if (g_nredo == g_redocap) { int ncap = g_redocap ? g_redocap * 2 : 64; vka_img **nq = realloc(g_redo, (size_t)ncap * sizeof *nq); if (!nq) return; g_redo = nq; g_redocap = ncap; }
    im->cpu_dirty = 1;
    g_redo[g_nredo++] = im;
}
void redo_forget_locked(vka_img *im) {   // (g_tmu held) im is about to be freed: its entry is emptied (the prepare skips it)
    for (int i = 0; i < g_nredo; i++) if (g_redo[i] == im) g_redo[i] = NULL;
    im->cpu_dirty = 0;
}
static void rw_fallback_whole_locked(vka_img *im);
void gpb_tex_cpu_written(const tex_t *t) {
    pthread_mutex_lock(&g_tmu);
    smap_ent *e = map_get(t->serial);
    if (!e) { cpuw_take(t->serial, 1); tf_mark_mode0(t->serial); }
    else if (e->im) { tf_img_mode0(e->im); rw_fallback_whole_locked(e->im); }
    pthread_mutex_unlock(&g_tmu);
}

typedef struct {
    vka_img *im;
    uint32_t level, layer;
    int32_t x, y, z;
    uint32_t w, h;
    uint8_t *data;
    size_t size;
    int copied;   // the drain recorded its copy (two copies over the same texels need a barrier between them)
} tex_region_write_t;
static tex_region_write_t *g_reg_writes;
static int g_nreg_writes, g_reg_writes_cap;
// Unreal grows a texture by copying the old mip chain into the new one, then writing the finer levels from the CPU. Giving the GPU ownership of the entire destination
// on that first copy drops those CPU writes. Frame 492 of Yoshi 1.0.1: 53 BC images with mip 0 all zero on the GPU and texels in the pool (including the 4096-wide lightmaps).
// mirror the level in guest layout like Metal. NVN's SPARSE texture layout in a CPU-accessible physical pool is fine; a virtual pool is not.
// also mirror NVN_TEXTURE_TARGET_2D_ARRAY layers and SPARSE plain-pool destinations (UE4 RHIAsyncReallocateTexture2D landscape heightmaps/materials),
// for every game since 0.1.11; the profile key sparse_plain_all off or DM_VK_SPARSE_PLAIN_ALL=0 keeps 2D-only and registered-destination mirroring, as before.
static int mirror_mip_storage(const tex_t *t, vka_img *im, unsigned lv, unsigned layer0, const NVNcopyRegion *r, int dst, int sp_all) {
    unsigned pf = 0;
    if (!t->mem || t->mem != im->mem || !t->pool || t->pool != im->pool || !im->pgen || im->pgen != nvn_pool_live(t->pool, &pf, NULL) ||
        (pf & (NVN_MEMORY_POOL_FLAGS_CPU_NO_ACCESS | NVN_MEMORY_POOL_FLAGS_VIRTUAL)) || im->gpu_owned || im->vpool || im->par || im->rsc ||
        memcmp(&t->d, &im->d, sizeof t->d) || im->samples != 1 || (!sp_all && im->layers != 1) || im->f.kind >= 3 ||
        !sparse_plain_mirror_target(t->d.target == NVN_TEXTURE_TARGET_2D, t->d.target == NVN_TEXTURE_TARGET_2D_ARRAY, sp_all) || lv >= t->d.levels || lv >= 32 ||
        (t->d.flags & (NVN_TEXTURE_FLAGS_IMAGE | NVN_TEXTURE_FLAGS_COMPRESSIBLE | NVN_TEXTURE_FLAGS_LINEAR | NVN_TEXTURE_FLAGS_LINEAR_RENDER_TARGET))) return 0;
    uint32_t w = t->d.width >> lv, h = t->d.height >> lv;
    if (!sp_all && (r->zoffset || (r->depth != 1 && r->depth != 0))) return 0;
    int nz = r->depth > 0 ? r->depth : 1;
    if (r->xoffset || r->yoffset || r->zoffset < 0 ||
        r->width != (int)(w ? w : 1) || r->height != (int)(h ? h : 1)) return 0;
    unsigned la0 = layer0 + (unsigned)r->zoffset;
    if (la0 + (unsigned)nz > im->layers) return 0;
    for (int z = 0; z < nz; z++) {
        unsigned la = la0 + (unsigned)z;
        uint64_t off, len; sub_range(&t->d, &t->L, lv, la, &off, &len);
        if (!len || off > t->L.size || len > t->L.size - off) return 0;
        uintptr_t lo = (uintptr_t)t->mem + off;
        if (dm_guest_unmapped(lo, len)) return 0;
        // WriteTexels of a different mip/layer (often the fine one that just streamed in) need not land before this copy. A write into this level+layer makes the CPU mirror ambiguous.
        if (im->rw_pend) for (int i = 0; i < g_nreg_writes; i++) if (g_reg_writes[i].im == im && g_reg_writes[i].level == lv && (!sp_all || g_reg_writes[i].layer == la)) return 0;   // with sparse_plain_all off any pending write on the level blocks, as before
        // A buffer write that prepare has not consumed can leave the image and storage with different bytes. An earlier buffer copy must not read our destination early.
        for (int i = 0; i < g_ngw; i++) {
            const gw_t *w_ = &g_gw[i];
            if ((w_->lo < lo + len && lo < w_->hi) || (dst && w_->kind == GW_COPY && w_->src < lo + len && lo < w_->src + (w_->hi - w_->lo))) return 0;
        }
    }
    return 1;
}
int vka_tex_mirror_mip(const p_copy_t2t *c, vka_img *s, vka_img *d) {   // called only after recording a plain image copy
    unsigned sl = c->has_sv && c->sv.set_levels ? c->sv.base_level : 0, dl = c->has_dv && c->dv.set_levels ? c->dv.base_level : 0;
    int sp_all = VKA_ENV("DM_VK_SPARSE_PLAIN_ALL", sparse_plain_all_default(DM_GAME_SPARSE_PLAIN_ALL)) != 0;
    unsigned sz0 = sp_all && c->has_sv && c->sv.set_layers ? c->sv.min_layer : 0, dz0 = sp_all && c->has_dv && c->dv.set_layers ? c->dv.min_layer : 0;
    if ((c->src->d.levels <= 1 && c->dst->d.levels <= 1) || s == d || c->src->d.format != c->dst->d.format || (c->flags & DM_COPY_RESOLVE)) return 0;
    // A new destination can still be entirely empty (ST_ZERO): its registration (or SPARSE in a plain CPU-accessible pool, unless sparse_plain_all is off) says to follow its first
    // CPU write. Take the flush registry lock before, not under, the image table lock (nvn_texture.c ft_flush calls gpb_tex_cpu_written under the registry lock).
    int registered = nvn_ft_tracked(c->dst->serial), sparse_plain = sparse_plain_mirror_dst((c->dst->d.flags & NVN_TEXTURE_FLAGS_SPARSE) != 0, VKA_ENV("DM_VK_SPARSE_PLAIN_TRACK", 1) != 0, sp_all), ok = 0;
    nvn_pool_use(1); pthread_mutex_lock(&g_tmu);
    // A raw global store names its pages only after completion; until the log is consumed, no guest level is known not to overlap it.
    if (g_gml_init) for (int i = 0; i < GML_N; i++) if (g_gml[i].used) goto out;
    if ((s->from_mem || s->track || s->wt) && (registered || sparse_plain || d->from_mem || d->track || d->wt) &&
        mirror_mip_storage(c->src, s, sl, sz0, &c->sr, 0, sp_all) && mirror_mip_storage(c->dst, d, dl, dz0, &c->dr, 1, sp_all) &&
        !nvn_tex_mirror_t2t(c->src, sl, sz0, &c->sr, c->dst, dl, dz0, &c->dr)) {

        d->from_mem = 1;
        // Tracked images see the mirror's dirty pages; WriteTexels images already have the VkImage copy. A previously empty / fill-once image starts following storage.
        if (!d->track && !d->wt) redo_add_locked(d);
        if (atomic_load_explicit(&vka_rb_track, memory_order_relaxed)) rb_written_locked(d);
        static unsigned n; if (n++ < 8) VLOG("streamed mip: serial %llu level %u -> serial %llu level %u (%dx%d): copied into guest storage too; destination keeps following CPU writes",
                                            (unsigned long long)c->src->serial, sl, (unsigned long long)c->dst->serial, dl, c->dr.width, c->dr.height);
        ok = 1;
    }
out:
    pthread_mutex_unlock(&g_tmu); nvn_pool_use(0);
    return ok;
}

// Texture follow (vka_texfollow.h): a flush over a registered texture (nvn_texture.c ft_flush, with no tex_flush_upload in force). As gpb_tex_cpu_written, except that a texture
// whose image is GPU content, or over whose storage a GPU-written image lies, is left as it is: the flush published CPU bytes beside it, not its content
void gpb_tex_flushed(const tex_t *t) {
    pthread_mutex_lock(&g_tmu);
    smap_ent *e = map_get(t->serial); vka_img *im = e ? e->im : NULL, *top = im && im->par ? im->par : im;
    const char *why = NULL;
    if (top && top->gpu_owned) why = "its image is GPU content";
    else if (gpu_image_over(t->mem)) why = "a GPU-written image starts at its storage";   // (another image: its own is not GPU content here)
    else if (tf_gpu_over(t->mem, t->L.size, top)) why = "a GPU-written image lies over its storage";
    if (why) {
        uint64_t k = g_tf_n[VKA_TF_FLUSH_GPU]++;
        if (k < 8) VLOG("texture follow: serial %llu %ux%u format %#x flushed by the CPU, not uploaded: %s (%llu so far)", (unsigned long long)t->serial, t->d.width, t->d.height, t->d.format, why, (unsigned long long)k + 1);
    } else if (!e) { cpuw_take(t->serial, 1); vksm_put(&g_tfcpuw, t->serial, NULL); g_tf_n[VKA_TF_FLUSH_NEW]++; }
    else if (im) {
        if (vka_tf_flush_takes(top->track)) top->tf = 1;   // (an image mode 0 tracks already stays mode 0's: vka_tf_flush_takes)
        if (top->tf && DM_GAME_TEX_FLUSH_UPLOAD) top->tf_key = 1;   // (mode 2: in place of tex_flush_upload's mark, which mode 0 tracks it with)
        rw_fallback_whole_locked(im); uint64_t k = g_tf_n[VKA_TF_FLUSH_REDO]++;
        if (k < 8) VLOG("texture follow: serial %llu %ux%u format %#x flushed by the CPU after its first use: uploaded again, then follows its storage (%llu so far)", (unsigned long long)t->serial, t->d.width, t->d.height, t->d.format, (unsigned long long)k + 1);
    }
    pthread_mutex_unlock(&g_tmu);
}
// Whether a region copy already recorded in this prepare writes texels this one also writes: the copies must then be separated by a barrier, since a write-after-write hazard
// between two transfer commands has no order of its own (a tile baked twice in one frame must keep the game's order)
static int reg_write_overlap(const tex_region_write_t *a, const tex_region_write_t *b) {
    if (!a->copied || a->im != b->im || a->level != b->level || a->layer != b->layer) return 0;
    return a->x < b->x + (int32_t)b->w && b->x < a->x + (int32_t)a->w && a->y < b->y + (int32_t)b->h && b->y < a->y + (int32_t)a->h;
}
// drop queued region writes for im (caller holds g_tmu).
// drop_refs=0 is for vka_tex_drop_pool (which forces im->refs = 1 and destroys it);
// drop_refs=1 is for coalescing/fallback while im remains live, releasing each entry's reference.
void rw_cancel_locked(vka_img *im, int drop_refs) {
    if (!im->rw_pend) return;
    int dropped = 0;
    for (int i = 0; i < g_nreg_writes; i++) {
        if (g_reg_writes[i].im == im) {
            free(g_reg_writes[i].data);
            g_reg_writes[i].data = NULL;
            g_reg_writes[i].im = NULL;
            g_reg_writes[i].copied = 0;
            dropped++;
        }
    }
    im->rw_pend = 0;
    while (g_nreg_writes > 0 && !g_reg_writes[g_nreg_writes - 1].im) g_nreg_writes--;
    if (drop_refs) {
        for (int i = 0; i < dropped; i++) unref_locked(im);
    }
}
// above this many pending region writes for one image in a single submission, a single whole-image re-upload from guest storage
// is cheaper than recording hundreds/thousands of vkCmdCopyBufferToImage commands; scaled by storage size so large tile atlases (e.g. 85 MiB) keep region copies.
static uint32_t rw_coalesce_limit(const vka_img *im) {
    uint64_t lim = im->L.size >> 14;   // ~1 region copy per 16 KiB (64 for <=1 MiB, 128 for 2 MiB, capped at 2048)
    if (lim < 64) lim = 64;
    if (lim > 2048) lim = 2048;
    return (uint32_t)lim;
}
static void rw_fallback_whole_locked(vka_img *im) {
    // Schedule whole-image upload from guest storage and drop any queued region writes for dst/im so vka_tex_prepare's drain (after g_redo) cannot overwrite it with older bytes.
    vka_img *dst = im->par ? im->par : im;
    redo_add_locked(dst);
    rw_cancel_locked(dst, 1);
    if (im != dst) rw_cancel_locked(im, 1);
}
// the overlap check of a prepare's region copies without the scan of every earlier copy. Metroid Dread redraws its map after Game Over → Continue with one
// WriteTexels per texel (main+0x160e80), tens of thousands of disjoint 1×1 copies in one prepare; checking each against all before it (O(n²), never an early exit, g_tmu
// held) kept the replay thread there for minutes while the game thread waited for g_tmu: no frames, the music on (issue #8). Only copies since the last barrier can
// overlap a new one; small copies (RW_SMALL texels or fewer) are kept as texels in a hash set, larger ones in a list scanned exactly, and a barrier empties both
enum { RW_SMALL = 16 };
static uint64_t *g_rw_set; static uint32_t g_rw_cap, g_rw_n;   // texel keys of the small copies since the last barrier (open addressing, 0 = empty)
static int *g_rw_large, g_rw_nlarge, g_rw_large_cap;            // indices of the larger copies since the last barrier
static uint64_t rw_key(const vka_img *im, uint32_t level, uint32_t layer, int32_t x, int32_t y) {
    uint64_t k = (uint64_t)(uintptr_t)im * 0x9E3779B97F4A7C15ull ^ ((uint64_t)level << 56) ^ ((uint64_t)layer << 44) ^ ((uint64_t)(uint32_t)y << 22) ^ (uint64_t)(uint32_t)x;
    return k ? k : 1;
}
static int rw_set_has(uint64_t k) {
    if (!g_rw_cap) return 0;
    for (uint32_t i = (uint32_t)(k >> 7) & (g_rw_cap - 1);; i = (i + 1) & (g_rw_cap - 1)) { if (g_rw_set[i] == k) return 1; if (!g_rw_set[i]) return 0; }
}
static void rw_set_add(uint64_t k) {
    if ((g_rw_n + 1) * 2 > g_rw_cap) {   // grow at half full
        uint32_t nc = g_rw_cap ? g_rw_cap * 2 : 4096; uint64_t *ns = calloc(nc, sizeof *ns); if (!ns) return;
        for (uint32_t i = 0; i < g_rw_cap; i++) if (g_rw_set[i]) { uint32_t j = (uint32_t)(g_rw_set[i] >> 7) & (nc - 1); while (ns[j]) j = (j + 1) & (nc - 1); ns[j] = g_rw_set[i]; }
        free(g_rw_set); g_rw_set = ns; g_rw_cap = nc;
    }
    uint32_t i = (uint32_t)(k >> 7) & (g_rw_cap - 1);
    while (g_rw_set[i]) { if (g_rw_set[i] == k) return; i = (i + 1) & (g_rw_cap - 1); }
    g_rw_set[i] = k; g_rw_n++;
}
static void rw_reset(void) { if (g_rw_n) memset(g_rw_set, 0, (size_t)g_rw_cap * sizeof *g_rw_set); g_rw_n = 0; g_rw_nlarge = 0; }
static int rw_small(const tex_region_write_t *w) { return (uint64_t)w->w * w->h <= RW_SMALL; }
// whether w writes texels a copy since the last barrier wrote (same answer as reg_write_overlap over those copies)
static int rw_overlaps(const tex_region_write_t *w, int since) {
    if (rw_small(w)) {
        for (uint32_t y = 0; y < w->h; y++) for (uint32_t x = 0; x < w->w; x++) if (rw_set_has(rw_key(w->im, w->level, w->layer, w->x + (int32_t)x, w->y + (int32_t)y))) return 1;
        for (int k = 0; k < g_rw_nlarge; k++) if (reg_write_overlap(&g_reg_writes[g_rw_large[k]], w)) return 1;
        return 0;
    }
    for (int j = since; j < (int)(w - g_reg_writes); j++) if (reg_write_overlap(&g_reg_writes[j], w)) return 1;   // a large copy: every copy since the barrier
    return 0;
}
static void rw_note(int i) {   // copy i recorded
    const tex_region_write_t *w = &g_reg_writes[i];
    if (rw_small(w)) { for (uint32_t y = 0; y < w->h; y++) for (uint32_t x = 0; x < w->w; x++) rw_set_add(rw_key(w->im, w->level, w->layer, w->x + (int32_t)x, w->y + (int32_t)y)); return; }
    if (g_rw_nlarge == g_rw_large_cap) { int nc = g_rw_large_cap ? g_rw_large_cap * 2 : 64; int *nl = realloc(g_rw_large, (size_t)nc * sizeof *nl); if (!nl) return; g_rw_large = nl; g_rw_large_cap = nc; }
    g_rw_large[g_rw_nlarge++] = i;
}


void gpb_tex_write_region(const tex_t *t, unsigned level, unsigned layer0, const NVNcopyRegion *r, const uint8_t *src, size_t row, size_t img) {
    if (!t || !r || !src) return;
    pthread_mutex_lock(&g_tmu);
    smap_ent *e = map_get(t->serial);
    vka_img *im = e ? e->im : NULL;
    if (!im) {
        cpuw_take(t->serial, 1); tf_mark_mode0(t->serial);
        pthread_mutex_unlock(&g_tmu);
        return;
    }
    vka_img *owner = im->par ? im->par : im;
    if (im->gpu_owned || owner->gpu_owned || img_pool_dead(im)) {
        pthread_mutex_unlock(&g_tmu);
        return;
    }
    // A texture the game updates through WriteTexels gets its content from those writes (the region copies below, or a whole re-upload): it stops following its pages. Tracking
    // it write-protected the pool memory around it, which is shared with command memory, and a large atlas faulted tens of thousands of times (Splatoon Raiders: 57,000 faults,
    // texture prepare 65-79 ms; untracked 5,900 and 1 ms). Its protected pages fault once each and are not protected again. A game that also fills the texture with plain CPU
    // stores is not followed from here on: if one exists, this is where it shows (the texture stays as WriteTexels left it)
    if (im->track || im->mode == ST_TRACK) { im->track = 0; im->mode = ST_FILL; }
    tf_img_untracked(im);
    im->wt = 1;
    if (owner->cpu_dirty) {
        // a whole-image re-upload from guest storage is already scheduled, and write_region_bl already wrote the pixels there
        if (owner->rw_pend) rw_cancel_locked(owner, 1);
        if (im != owner && im->rw_pend) rw_cancel_locked(im, 1);
        pthread_mutex_unlock(&g_tmu);
        return;
    }
    const vka_fmt *f = &im->f;
    int nz = r->depth ? r->depth : 1;
    // The raw guest bytes are only the image's texels when no conversion lies between them (depth/stencil, video, a mapped format: the whole-image upload handles those),
    // and only valid Vulkan usage inside the image: otherwise the storage holds the write and the next prepare reads all of it
    uint32_t lw = im->w >> level ? im->w >> level : 1, lh = im->h >> level ? im->h >> level : 1;
    // (an image from a finer texture level, a soft or sparse texture's: im->base, its levels are not the texture's; the whole re-upload maps them)
    if (f->kind >= 3 || im->m.z || im->is_video || im->par || im->base || im->rsc /* a scaled image (DM_RES_SCALE): the region is the texture's pixels; the whole upload makes it 1x first */ || level >= im->levels || r->zoffset < 0 || nz < 0 || layer0 + (unsigned)r->zoffset + (unsigned)nz > im->layers ||
        r->xoffset < 0 || r->yoffset < 0 || r->width <= 0 || r->height <= 0 ||
        (uint64_t)r->xoffset + (uint64_t)r->width > lw || (uint64_t)r->yoffset + (uint64_t)r->height > lh ||
        // a compressed copy (Vulkan): offsets on block corners, an extent of whole blocks or one reaching the level's edge
        r->xoffset % f->bw || r->yoffset % f->bh || (r->width % f->bw && (uint32_t)(r->xoffset + r->width) != lw) || (r->height % f->bh && (uint32_t)(r->yoffset + r->height) != lh)) {
        rw_fallback_whole_locked(im);
        pthread_mutex_unlock(&g_tmu);
        return;
    }
    uint32_t bx = (r->width + f->bw - 1) / f->bw;
    uint32_t by = (r->height + f->bh - 1) / f->bh;
    size_t row_bytes = (size_t)bx * f->bpb;
    size_t slice_bytes = row_bytes * by;
    size_t src_row = row ? row : row_bytes;
    size_t src_img = img ? img : src_row * by;
    if (!slice_bytes) {
        pthread_mutex_unlock(&g_tmu);
        return;
    }
    if ((uint64_t)im->rw_pend + (uint64_t)(unsigned)nz > rw_coalesce_limit(im)) {
        static int n_rw_coal;
        if (n_rw_coal++ < 8)
            VLOG("region write serial %llu (%ux%u): %u pending writes coalesced into whole-image upload",
                 (unsigned long long)im->serial, im->w, im->h, im->rw_pend);
        rw_fallback_whole_locked(im);
        pthread_mutex_unlock(&g_tmu);
        return;
    }
    for (int z = 0; z < nz; z++) {
        uint8_t *data = malloc(slice_bytes);
        if (!data) {
            rw_fallback_whole_locked(im);
            break;
        }
        for (uint32_t y = 0; y < by; y++) {
            memcpy(data + (size_t)y * row_bytes,
                   src + (size_t)z * src_img + (size_t)y * src_row,
                   row_bytes);
        }
        if (g_nreg_writes == g_reg_writes_cap) {
            int ncap = g_reg_writes_cap ? g_reg_writes_cap * 2 : 32;
            tex_region_write_t *nw = realloc(g_reg_writes, (size_t)ncap * sizeof *g_reg_writes);
            if (!nw) {
                free(data);
                rw_fallback_whole_locked(im);
                break;
            }
            g_reg_writes = nw;
            g_reg_writes_cap = ncap;
        }
        g_reg_writes[g_nreg_writes++] = (tex_region_write_t){
            .im = im,
            .level = level,
            .layer = layer0 + (unsigned)(r->zoffset + z),
            .x = r->xoffset,
            .y = r->yoffset,
            .z = 0,
            .w = (uint32_t)r->width,
            .h = (uint32_t)r->height,
            .data = data,
            .size = slice_bytes,
        };
        im->refs++;
        im->rw_pend++;   // (not evicted while it waits: vka_tex_prune_locked)
        im->sb_ok = 0;   // DM_VK_REUP_SAME: a region write changes the image
    }
    pthread_mutex_unlock(&g_tmu);
}
void vka_tex_prepare(VkCommandBuffer cb, uint64_t fence) {   // image retirement covers the recording submission
    bindless_init();
    nvn_pool_use(1);   // the re-uploads below read guest storage: no pool is finalized (and unmapped) under them. Taken before g_tmu, as write_tex does
    pthread_mutex_lock(&g_tmu);
    g_recorded_fence = vto_retire_fence(g_recorded_fence, fence);   // before draining writes or releasing the table lock; never move back on another queue
    pfb_consume_locked();   // the texture IDs read through the pool in submissions done: their images stamped used, null slots written again with their images ("Texture pool reads")
    vka_tex_prune_locked();   // (the limit measured again every 60 frames; nothing to do under it)
    // fallback for reads the draw/dispatch hook cannot see: a bindless texture-pool handle is read with
    // r[i].tid == 0, so no sampled ID names its BC alias. Drain only what is still queued from earlier
    // submissions, before this submission's commands are recorded; intra-submission ordering is unchanged.
    bc_sync_flush_locked(cb, NULL, 0, NULL, 0, "submit (previous)");
    int n_up = 0;
    for (int i = 0; i < g_nredo; i++) {   // CPU writes to textures that already have an image (WriteTexels): from now on they follow their storage
        vka_img *im = g_redo[i];   // (NULL: freed while queued, redo_forget_locked)
        if (!im || !im->cpu_dirty) continue;
        im->cpu_dirty = 0;
        if (im->gpu_owned || img_pool_dead(im)) continue;
        if (im->tf && tf_skip_locked(im)) continue;   // (texture follow)
        tex_t t = {0}; t.serial = im->serial; t.d = im->d; t.L = im->L; t.mem = (uint8_t *)im->mem;
        nvn_tex_layout(&t.d, &t.L);
        if (im->vtrack) { sparse_refresh(im, cb); g_reup++; n_up++; continue; }
        if (!im->wt && !im->track && (im->span = nvn_dirty_span(t.mem, t.L.size))) im->track = 1;
        if (im->track) upload_tracked(im, &t, cb); else upload_fill(im, &t, cb);
        g_reup++; n_up++;
    }
    g_nredo = 0;
    int any_rw = 0;
    if (n_up && g_nreg_writes) vka_barrier(cb);   // the whole-image uploads above before the region copies below, which may write the same texels
    rw_reset(); int rw_since = 0;   // copies since the last barrier (rw_overlaps)
    for (int i = 0; i < g_nreg_writes; i++) {
        tex_region_write_t *w = &g_reg_writes[i];
        vka_img *im = w->im;
        if (!im) continue;                    // its image went with its pool before the copy (rw_cancel_locked)
        if (im->rw_pend) im->rw_pend--;       // (the entry's own reference is let go below)
        if (!im->gpu_owned && !img_pool_dead(im) && !im->rsc) {   // rsc (a region in the texture's pixels: never into a scaled image, which the GPU owns anyway)
            vka_span s;
            if (vka_scratch(w->size, 16, &s)) {
                if (rw_overlaps(w, rw_since)) { vka_barrier(cb); rw_reset(); rw_since = i; }   // only copies since the last barrier, small ones by texel (rw_overlaps)
                memcpy(s.ptr, w->data, w->size);
                VkBufferImageCopy c = {
                    .bufferOffset = s.off,
                    .bufferRowLength = 0,
                    .bufferImageHeight = 0,
                    .imageSubresource = {
                        .aspectMask = im->aspect,
                        .mipLevel = w->level,
                        .baseArrayLayer = w->layer,
                        .layerCount = 1,
                    },
                    .imageOffset = {w->x, w->y, w->z},
                    .imageExtent = {w->w, w->h, 1},
                };
                vk.vkCmdCopyBufferToImage(cb, s.buf, im->img, VK_IMAGE_LAYOUT_GENERAL, 1, &c);
                w->copied = 1;
                rw_note(i);   // (rw_overlaps)
                any_rw = 1;
                atomic_fetch_add_explicit(&g_up_bytes, w->size, memory_order_relaxed);
                g_reup++;
                static int n_rw_log;
                if (n_rw_log++ < 16) VLOG("region write serial %llu: %ux%u at [%d,%d] level %u layer %u (%zu bytes copied to image)",
                                         (unsigned long long)im->serial, w->w, w->h, w->x, w->y, w->level, w->layer, w->size);
            } else redo_add_locked(im);   // no staging: the storage holds the write, read it again at the next prepare
        }
        free(w->data);
        unref_locked(im);
    }
    g_nreg_writes = 0;
    if (any_rw) vka_barrier(cb);
    // GPU writes whose submission is done: the images over them that did not get their bytes are uploaded again (see gw_t above)
    gml_poll();
    if (vka_nan_on()) watch_scan(cb);
    static uint64_t nprep, kinds[4], ntake; nprep++;
    if (vka_nan_on()) { for (int i = 0; i < g_ngw; i++) if (g_gw[i].fence && g_gw[i].fence <= vka_done()) kinds[g_gw[i].kind]++;
        if (nprep % 600 == 0) VLOG("NaN scan: GPU writes into guest memory done so far: %llu copies, %llu fills, %llu inline updates, %llu stores / texture → buffer copies (%llu pages from raw global memory logs, %llu logs full, %llu without a log); textures re-uploaded after them %llu", (unsigned long long)kinds[0], (unsigned long long)kinds[1], (unsigned long long)kinds[2], (unsigned long long)kinds[3], (unsigned long long)g_gml_pages, (unsigned long long)g_gml_full, (unsigned long long)g_gml_none, (unsigned long long)g_gw_late); }
    (void)ntake;
    if (g_ngw) {
        // The images whose content comes from their storage, by start address, searched for each done write (hundreds a frame, thousands of images). The live images with
        // storage are kept sorted by address while none joins or leaves (g_live_gen; an image's storage address never changes): each submission with a done write sorted
        // all of them again (DM_VK_GW_SORT_KEEP, live, default 1; 0: filtered and sorted at each, as before). Which of them take part (from_mem, gpu_owned, vpool, a dead
        // pool can change) is checked at each use, and the scan's reach (maxsz) is the largest of those that take part, as before; images at one address keep an order qsort
        // does not promise either way
        static vka_img **by; static int bycap, nall; static uint64_t by_gen = ~0ull; int nby = 0; uint64_t maxsz = 0, done = vka_done(); int k = 0, any = 0;
        g_gw_done = done;   // what counts as done until the next prepare (vka_tex_gw_tbuf_pending)
        int keep = VKA_ENV("DM_VK_GW_SORT_KEEP", 1) != 0;
        #define GW_TAKES(im) ((im)->from_mem && !(im)->gpu_owned && (im)->mem && !(im)->vpool && !img_pool_dead(im))
        for (int i = 0; i < g_ngw && !any; i++) any = g_gw[i].fence && g_gw[i].fence <= done;
        if (any) {
            if (bycap < g_nlive) { bycap = g_nlive + 256; by = realloc(by, (size_t)bycap * sizeof *by); by_gen = ~0ull; }
            if (keep) {
                if (by_gen != g_live_gen) { nall = 0; for (int j = 0; j < g_nlive; j++) if (g_live[j]->mem) by[nall++] = g_live[j]; qsort(by, (size_t)nall, sizeof *by, img_by_mem); by_gen = g_live_gen; }
                nby = nall; for (int j = 0; j < nby; j++) if (GW_TAKES(by[j]) && by[j]->L.size > maxsz) maxsz = by[j]->L.size;
            } else {
                by_gen = ~0ull;
                for (int j = 0; j < g_nlive; j++) { vka_img *im = g_live[j]; if (GW_TAKES(im)) { by[nby++] = im; if (im->L.size > maxsz) maxsz = im->L.size; } }
                qsort(by, (size_t)nby, sizeof *by, img_by_mem);
            }
        }
        for (int i = 0; i < g_ngw; i++) {
            gw_t *w = &g_gw[i];
            if (!w->fence || w->fence > done) { g_gw[k++] = *w; continue; }
            int lo = 0, hi = nby;   // the first image starting at or after the write's end
            while (lo < hi) { int m = (lo + hi) / 2; if ((uint64_t)(uintptr_t)by[m]->mem < w->hi) lo = m + 1; else hi = m; }
            for (int j = lo - 1; j >= 0 && (uint64_t)(uintptr_t)by[j]->mem + maxsz > w->lo; j--) {
                vka_img *im = by[j]; uint64_t a = (uint64_t)(uintptr_t)im->mem;
                if (w->lo >= a + im->L.size || im->gw_seen >= w->seq || im->gpu_owned) continue;
                if (keep && !GW_TAKES(im)) continue;
                tex_t t = {0}; t.serial = im->serial; t.d = im->d; t.L = im->L; t.mem = (uint8_t *)im->mem;
                if (im->track) upload_tracked(im, &t, cb); else upload_fill(im, &t, cb);
                g_gw_late++; if (g_gw_late <= 8 || !(g_gw_late & (g_gw_late - 1))) VLOG("textures re-uploaded after a GPU write into their storage: %llu (uploads that applied pending GPU writes: %llu; pages raw global memory stores wrote: %llu)", (unsigned long long)g_gw_late, (unsigned long long)g_gw_over, (unsigned long long)g_gml_pages);
                if (g_gw_late <= 8) VLOG("texture serial %llu %ux%u format %#x: a GPU write into its storage (%s %#llx+%#llx) is done, re-uploaded", (unsigned long long)im->serial, im->w, im->h, im->d.format,
                                          w->kind == GW_COPY ? "copy" : w->kind == GW_FILL ? "fill" : w->kind == GW_UPDATE ? "inline update" : "store", (unsigned long long)w->lo, (unsigned long long)(w->hi - w->lo));
            }
            if (w->kind == GW_OPAQUE && w->value) atomic_fetch_sub_explicit(&g_gw_tb, 1, memory_order_relaxed);   // (g_gw_tb)
            free(w->data);
        }
        #undef GW_TAKES
        if (k != g_ngw) { g_ngw = k; for (int x = 0; x < GWIX_N; x++) vksx_clear(&g_gwix[x]); gwix_index_from(0); }   // (gwix)
        // rebuild chunk bloom filters from remaining pending writes
        gwf_clear(&g_gwf); gwf_clear(&g_gwtbf);
        for (int i = 0; i < g_ngw; i++) {
            gwf_add(&g_gwf, g_gw[i].lo, g_gw[i].hi);
            if (g_gw[i].kind == GW_OPAQUE && g_gw[i].value) gwf_add(&g_gwtbf, g_gw[i].lo, g_gw[i].hi);
        }
        atomic_store_explicit(&g_ngw_atom, g_ngw, memory_order_release);
    }
    // Tracked images whose pages the CPU wrote since their last upload (a write to a protected page moves the dirty clock, so nothing is scanned while it stands still)
    // Sparse pools' textures also when a mapping request came since (the page table's generation moved)
    // Video pictures: the scan below runs when a picture was written into a video pool or a pool came or went since the last one (before 2026-11-10 every live image
    // was asked dm_codec_is_video_mem, a lock and 64 slots, at every submission to find that out, and again in the scan: "Live images" above); an image is asked again
    // only after a pool came or went (vka_img.vep). The counts are read before the scan, so a picture written during it moves them for the next submission
    static uint64_t seen, vseen, vw_seen, ve_seen; uint64_t now = nvn_dirty_now(), vnow = nvn_sparse_gen(), vw = dm_codec_video_writes(), ve = dm_codec_video_epoch();
    int vid_new = vw != vw_seen || ve != ve_seen;
    static int g_wbf_wait; static uint64_t g_wbf_up, g_wbf_waits; uint64_t done = vka_done();   // g_wbf_wait: a GPU-written linear texture waited for its copy-back in the last scan
    int full_scan = now != seen || vnow != vseen || vid_new;   // (else the scan runs only for the images that waited for a copy-back: vka_wbfollow.h wbf_visit)
    if (full_scan || g_wbf_wait) {
        seen = now; vseen = vnow; vw_seen = vw; ve_seen = ve; g_wbf_wait = 0;
        for (int i = 0; i < g_nlive; i++) {
            vka_img *im = g_live[i];
            if (!wbf_visit(full_scan, im->wbf_waiting)) continue;
            im->wbf_waiting = 0;   // (set again below while it still waits)
            if (img_pool_dead(im)) continue;
            if (!im->is_video && im->mem && im->vep != ve) {
                uint32_t vs = 0; im->vep = ve;
                if (dm_codec_is_video_mem(im->mem, im->L.size, &vs)) {
                    im->is_video = 1;
                    im->d.flags |= NVN_TEXTURE_FLAGS_LINEAR;
                    if (!im->d.stride) im->d.stride = vs;
                    im->track = 1;
                    im->gpu_owned = 0;
                    for (int id = 0; id < g_ntreg; id++) {
                        treg_ent *te = treg_at(id);
                        if (te->t.serial == im->serial) {
                            te->t.d.flags |= NVN_TEXTURE_FLAGS_LINEAR;
                            if (!te->t.d.stride) te->t.d.stride = vs;
                        }
                    }
                    VLOG("texture serial %llu: late video pool detection in prepare, marked linear (stride %u)", (unsigned long long)im->serial, vs);
                }
            }
            if (im->is_video && im->mem) {
                uint64_t vg = dm_codec_video_gen(im->mem);
                if (vg != im->vgen) {
                    im->vgen = vg;
                    tex_t t = {0}; t.serial = im->serial; t.d = im->d; t.L = im->L; t.mem = (uint8_t *)im->mem;
                    upload(im, &t, cb);
                    g_reup++;
                    continue;
                }
            }
            if (im->vbind && im->mem) { if (nvn_sparse_since(im->vpool, (uint64_t)(uintptr_t)im->mem, im->L.size, im->vgen, im->stamp)) sparse_bind(im, cb, 0); continue; }   // (GPU-written: binds only)
            if (im->vtrack && !im->gpu_owned && im->mem) {
                if (!nvn_sparse_since(im->vpool, (uint64_t)(uintptr_t)im->mem, im->L.size, im->vgen, im->stamp)) continue;
                sparse_refresh(im, cb);
                if (g_reup++ < 8) VLOG("sparse texture serial %llu %ux%u format %#x: its mappings or pages changed, re-uploaded", (unsigned long long)im->serial, im->w, im->h, im->d.format);
                continue;
            }
            if (!im->track || !im->mem) continue;
            // A GPU-written image's content is the GPU's, except a linear one's once its copy-back has run: then the CPU's later writes to the storage are uploaded (vka_wbfollow.h:
            // Mario Tennis Fever clears its 8192x2048 R8 glyph cache on the GPU and rasterizes glyphs into it on the CPU; skipped, every text box was blank). While the copy-back
            // is queued or on the GPU the image waits, and the scan runs again at the next prepare even if the CPU writes nothing more (g_wbf_wait)
            if (!wbf_follows(im->gpu_owned, img_wb_kind(im), im->wb_pending, im->wb_fence, done)) {
                if (im->gpu_owned && img_wb_kind(im) && (im->wb_pending || done < im->wb_fence)) { g_wbf_wait = 1; im->wbf_waiting = 1; g_wbf_waits++; }
                continue;
            }
            int wbf = im->gpu_owned;   // (counted below once its pages were found written)
            uint64_t size = im->L.size;
            if (!im->span) im->span = nvn_dirty_span(im->mem, size);
            if (!nvn_dirty_since_span(im->span, im->mem, size, im->stamp)) continue;
            if (img_edges_clean(im)) continue;
            if (im->tf && tf_skip_locked(im)) continue;   // (texture follow: a GPU write over the storage since its last upload wins)
            size_t lo, hi;
            if (!nvn_dirty_bounds_since(im->span, im->mem, size, im->stamp, &lo, &hi)) continue;
            reup_note(im, lo, hi);   // DM_VK_REUP_LOG
            uint64_t sst; if (same_skip(im, &lo, &hi, &sst)) continue;   // DM_VK_REUP_SAME (may narrow [lo, hi) to the changed pages)
            tex_t t = {0}; t.serial = im->serial; t.d = im->d; t.L = im->L; t.mem = (uint8_t *)im->mem;
            if (wbf) { uint64_t k = ++g_wbf_up; if (k <= 4 || !(k & (k - 1))) VLOG("texture serial %llu %ux%u format %#x: the CPU wrote it after its copy-back, its written part uploaded (%llu so far; %llu scans waited for a copy-back)",
                                                                         (unsigned long long)im->serial, im->w, im->h, im->d.format, (unsigned long long)k, (unsigned long long)g_wbf_waits); }
            int rows = VKA_ENV("DM_VK_ROWS", 1);
            if (rows && upload_rows_tracked(im, &t, cb, lo, hi)) { same_note(im, lo, hi, sst); continue; }   // same_note (DM_VK_REUP_SAME)
            if (upload_bands_tracked(im, &t, cb, lo, hi, im->stamp)) { same_note(im, lo, hi, sst); if (g_reup++ < 8) VLOG("texture serial %llu %ux%u format %#x: the bands of its storage that changed re-uploaded", (unsigned long long)im->serial, im->w, im->h, im->d.format); continue; }
            upload_tracked(im, &t, cb); same_note(im, lo, hi, sst);
            if (g_reup++ < 8) VLOG("texture serial %llu %ux%u format %#x flags %#x target %d: its storage changed, re-uploaded", (unsigned long long)im->serial, im->w, im->h, im->d.format, im->d.flags, im->d.target);
        }
    }
    reup_print();   // DM_VK_REUP_LOG
    { void nvn_dirty_fault_sites_tick(void); nvn_dirty_fault_sites_tick(); }   // DM_DIRTY_FAULT_SITES (nvn_dirty.c)
    nvn_pool_use(0);   // (write_tex takes it again for each ID, after letting g_tmu go: never twice on one thread)
    if (!g_set) { g_ntd = g_nsd = 0; if (g_tdflag) memset(g_tdflag, 0, 1 << 20); if (g_sdflag) memset(g_sdflag, 0, 4096 * 8); pthread_mutex_unlock(&g_tmu); return; }   // the 32,768 sampler dirty flags
    enum { BATCH = 64 }; VkWriteDescriptorSet w[BATCH]; VkDescriptorImageInfo ii[BATCH]; int nw = 0;
    for (int k = 0; k < g_ntd; k++) {
        int id = g_tdirty[k]; g_tdflag[id] = 0;
        if (id >= (int)(treg_lookup(id)->img ? g_nimg_slots : g_ntex_slots)) { VRED_ONCE("texture ID %d beyond the table", id); continue; }
        uint64_t ser = 0; write_tex(id, cb, &w[nw], &ii[nw], &ser);
        if (w[nw].pImageInfo->imageView && slot_put_locked((int)w[nw].dstBinding, id, w[nw].pImageInfo->imageView, ser, 2)) nw++;   // (a slot that holds that view already: not written again)
        if (nw == BATCH) { vk.vkUpdateDescriptorSets(V.dev, (uint32_t)nw, w, 0, NULL); nw = 0; }
    }
    g_ntd = 0;
    for (int k = 0; k < g_nsd; k++) {
        int id = g_sdirty[k]; g_sdflag[id] = 0;
        if (id >= (int)g_nsamp_slots) { VRED_ONCE("sampler ID %d beyond the table (%u)", id, g_nsamp_slots); continue; }
        VkSampler s = sampler_of(&g_sreg[id]); if (!s) continue;
        ii[nw] = (VkDescriptorImageInfo){s, VK_NULL_HANDLE, VK_IMAGE_LAYOUT_UNDEFINED};
        w[nw] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = g_set, .dstBinding = 1, .dstArrayElement = (uint32_t)id, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_SAMPLER, .pImageInfo = &ii[nw]};
        if (++nw == BATCH) { vk.vkUpdateDescriptorSets(V.dev, (uint32_t)nw, w, 0, NULL); nw = 0; }
    }
    g_nsd = 0;
    if (nw) vk.vkUpdateDescriptorSets(V.dev, (uint32_t)nw, w, 0, NULL);
    pthread_mutex_unlock(&g_tmu);
}
// ---------- CPU texel reads (nvnTextureReadTexels, gpb_read_texels) ----------
// The game reads a texture's texels into its own memory. Two sources:
// - the GPU never wrote it: its guest storage holds the content, read (and de-swizzled) there;
// - the GPU wrote it (render target, copy destination, shader image): copied back from its Vulkan image.
// Android used to leave the destination unwritten: Pokémon Pokopia's sky was black (it reads back a GPU-written 30x16 texture).
static pthread_mutex_t g_rtmu = PTHREAD_MUTEX_INITIALIZER;
static VkCommandPool g_rtpool; static VkCommandBuffer g_rtcb; static VkFence g_rtfe; static VkBuffer g_rtbuf; static VkDeviceMemory g_rtmem; static void *g_rtmap; static VkDeviceSize g_rtsize;
static int rt_buf(VkDeviceSize n) {   // the host-visible buffer the GPU copies into, grown to n bytes (under g_rtmu)
    if (g_rtsize >= n) return 1;
    if (g_rtbuf) { vk.vkDestroyBuffer(V.dev, g_rtbuf, NULL); vk.vkFreeMemory(V.dev, g_rtmem, NULL); g_rtbuf = VK_NULL_HANDLE; g_rtmem = VK_NULL_HANDLE; g_rtsize = 0; }
    VkBufferCreateInfo bi = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = n, .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT};
    if (vk.vkCreateBuffer(V.dev, &bi, NULL, &g_rtbuf)) { g_rtbuf = VK_NULL_HANDLE; return 0; }
    VkMemoryRequirements mr; vk.vkGetBufferMemoryRequirements(V.dev, g_rtbuf, &mr);
    uint32_t t = vka_mem_type(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT | VK_MEMORY_PROPERTY_HOST_CACHED_BIT, 0);
    if (t == UINT32_MAX) t = vka_mem_type(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT, 0);
    VkMemoryAllocateInfo ai = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = t};
    if (t == UINT32_MAX || vk.vkAllocateMemory(V.dev, &ai, NULL, &g_rtmem) || vk.vkBindBufferMemory(V.dev, g_rtbuf, g_rtmem, 0) || vk.vkMapMemory(V.dev, g_rtmem, 0, VK_WHOLE_SIZE, 0, &g_rtmap)) {
        if (g_rtmem) vk.vkFreeMemory(V.dev, g_rtmem, NULL);
        vk.vkDestroyBuffer(V.dev, g_rtbuf, NULL); g_rtbuf = VK_NULL_HANDLE; g_rtmem = VK_NULL_HANDLE; return 0;
    }
    g_rtsize = n; return 1;
}
// Copies region r of the image's level / layers into dst: one copy submitted once the queue is idle (so the GPU's writes are done), then waited for. 0 = not done
static int rt_gpu(vka_img *im, unsigned level, unsigned layer0, const NVNcopyRegion *r, uint8_t *dst, size_t row, size_t img, size_t wb, size_t hb, int nz) {
    uint32_t lv = level;
    if (!vka_img_lv(im, &lv) || im->samples > 1 || (im->aspect & ~(VkImageAspectFlags)VK_IMAGE_ASPECT_COLOR_BIT)) return 0;
    int bw, bh, gbpb = nvn_fmt_bpb(im->d.format, &bw, &bh);
    if (gbpb != im->f.bpb || bw != im->f.bw || bh != im->f.bh) return 0;   // the image is not in the guest's bytes (a substituted format)
    int is3d = im->d.target == NVN_TEXTURE_TARGET_3D;
    VkDeviceSize n = (VkDeviceSize)wb * hb * nz;
    pthread_mutex_lock(&g_rtmu);
    int ok = 0;
    if (!g_rtpool) { VkCommandPoolCreateInfo pi = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, .queueFamilyIndex = V.qf};
                     if (vk.vkCreateCommandPool(V.dev, &pi, NULL, &g_rtpool)) g_rtpool = VK_NULL_HANDLE; }
    if (g_rtpool && !g_rtcb) { VkCommandBufferAllocateInfo ai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = g_rtpool, .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount = 1};
                               if (vk.vkAllocateCommandBuffers(V.dev, &ai, &g_rtcb)) g_rtcb = VK_NULL_HANDLE; }
    if (!g_rtfe) { VkFenceCreateInfo fi = {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; if (vk.vkCreateFence(V.dev, &fi, NULL, &g_rtfe)) g_rtfe = VK_NULL_HANDLE; }
    VkCommandBuffer cb = g_rtcb; VkFence fe = g_rtfe;
    if (cb && fe && rt_buf(n) && vka_queue_idle()) {
        if (!vk.vkResetCommandBuffer(cb, 0) && !vk.vkResetFences(V.dev, 1, &fe)) {
            VkCommandBufferBeginInfo bi = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
            vk.vkBeginCommandBuffer(cb, &bi);
            VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_MEMORY_WRITE_BIT, .dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT};
            vk.vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 1, &mb, 0, NULL, 0, NULL);
            VkBufferImageCopy c[64]; int nc = 0;
            for (int z = 0; z < nz && nc < 64; z++) {
                uint32_t sl = is3d ? 0 : layer0 + (uint32_t)r->zoffset + (uint32_t)z;
                if (!is3d && sl >= im->layers) break;
                c[nc++] = (VkBufferImageCopy){(VkDeviceSize)z * wb * hb, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, lv, sl, 1},
                                              {r->xoffset, r->yoffset, is3d ? r->zoffset + z : 0}, {(uint32_t)r->width, (uint32_t)(r->height > 0 ? r->height : 1), 1}};
            }
            // a scaled image (vka_resscale.inc: one level, one layer) is read through a 1x scratch image: the region blitted to the texture's size, then
            // copied as before. Its size, scale and handle are read under vka_rs_mu, which a change of scale on the recording thread only tries to take
            int rs_lock = vka_rs_on(); VkImage rsrc = VK_NULL_HANDLE;
            if (rs_lock) pthread_mutex_lock(&vka_rs_mu);
            if (im->rsc) {
                int32_t sx = r->xoffset, sy = r->yoffset, sw = r->width, sh = r->height > 0 ? r->height : 1, rw = sw, rh = sh;
                VkImage si = nc == 1 && nz == 1 && vka_rs_rect(im, &sx, &sy, &sw, &sh) ? rs_rt_scratch(im->f.vk, (uint32_t)rw, (uint32_t)rh) : VK_NULL_HANDLE;
                if (si) {
                    VkImageSubresourceLayers l0 = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1};
                    VkImageBlit bl = {l0, {{sx, sy, 0}, {sx + sw, sy + sh, 1}}, l0, {{0, 0, 0}, {rw, rh, 1}}};
                    vka_img_barrier(cb, si, VK_IMAGE_ASPECT_COLOR_BIT, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_GENERAL);
                    vk.vkCmdBlitImage(cb, im->img, VK_IMAGE_LAYOUT_GENERAL, si, VK_IMAGE_LAYOUT_GENERAL, 1, &bl, feats(im->f.vk) & VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT ? VK_FILTER_LINEAR : VK_FILTER_NEAREST);
                    VkMemoryBarrier sb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT};
                    vk.vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 1, &sb, 0, NULL, 0, NULL);
                    c[0].imageSubresource = l0; c[0].imageOffset = (VkOffset3D){0, 0, 0};
                    rsrc = si;
                } else nc = 0;   // (no scratch image, or nothing of the region inside: the read falls back to the storage, as any GPU read that fails)
            }
            if (nc) vk.vkCmdCopyImageToBuffer(cb, rsrc ? rsrc : im->img, VK_IMAGE_LAYOUT_GENERAL, g_rtbuf, (uint32_t)nc, c);
            if (rs_lock) pthread_mutex_unlock(&vka_rs_mu);

            VkMemoryBarrier hb_ = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT};
            vk.vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &hb_, 0, NULL, 0, NULL);
            vk.vkEndCommandBuffer(cb);
            VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
            pthread_mutex_lock(&V.qmu); VkResult sr = vk.vkQueueSubmit(V.q, 1, &si, fe); pthread_mutex_unlock(&V.qmu);
            if (nc == nz && !sr && !vk.vkWaitForFences(V.dev, 1, &fe, VK_TRUE, vka_hang_ns())) {
                for (int z = 0; z < nz; z++) for (size_t y = 0; y < hb; y++) memcpy(dst + z * img + y * row, (uint8_t *)g_rtmap + ((size_t)z * hb + y) * wb, wb);
                ok = 1;
            }
        }
    }
    pthread_mutex_unlock(&g_rtmu);
    return ok;
}
// (nvn_texture.c read_texels: the game has waited for the GPU, as NVN requires; row and img are dst's pitches)
void gpb_read_texels(const tex_t *t, unsigned level, unsigned layer0, const NVNcopyRegion *r, uint8_t *dst, size_t row, size_t img) {
    if (!t || !r || !dst) return;
    int bw, bh, bpb = nvn_fmt_bpb(t->d.format, &bw, &bh);
    int nz = r->depth > 0 ? r->depth : 1, is3d = t->d.target == NVN_TEXTURE_TARGET_3D;
    if (!bpb || r->width <= 0) return;
    int rh = r->height > 0 ? r->height : 1;
    size_t wb = (size_t)((r->width + bw - 1) / bw) * bpb, hb = (size_t)(rh + bh - 1) / bh, x0 = (size_t)(r->xoffset / bw) * bpb, y0 = (size_t)r->yoffset / bh;
    uint32_t lw = t->d.width >> level ? t->d.width >> level : 1, lh = t->d.height >> level ? t->d.height >> level : 1, lz = is3d ? (t->d.depth >> level ? t->d.depth >> level : 1) : 1;
    size_t lp = (size_t)((lw + bw - 1) / bw) * bpb, lr = (lh + bh - 1) / bh;
    // The region in whole blocks must lie inside the level, its depth or the texture's layers (as WriteTexels); summed in 64 bits, so a huge size cannot wrap. Outside: zeros
    int inside = r->xoffset >= 0 && r->yoffset >= 0 && r->zoffset >= 0 && r->height >= 0 && r->depth >= 0 &&
                 (uint64_t)r->xoffset / bw + ((uint64_t)r->width + bw - 1) / bw <= lp / bpb && (uint64_t)r->yoffset / bh + ((uint64_t)rh + bh - 1) / bh <= lr &&
                 (is3d ? (uint64_t)r->zoffset + nz <= lz : (uint64_t)layer0 + r->zoffset + nz <= t->L.layers);
    vka_img *im = inside && vka_ok() ? vka_tex_acquire(t->serial) : NULL;
    int gpu = im && im->gpu_owned, done = 0; const char *how = "storage";
    // Vulkan's copy takes offsets on block corners and an extent of whole blocks or one reaching the level's edge, no larger than the level in texels; else the storage is read
    if (gpu && !(r->xoffset % bw) && !(r->yoffset % bh) && (!(r->width % bw) || (uint64_t)r->xoffset + r->width >= lw) && (!(rh % bh) || (uint64_t)r->yoffset + rh >= lh)) {
        NVNcopyRegion g = *r;
        if ((uint64_t)g.xoffset + g.width > lw) g.width = (int)(lw - (uint32_t)g.xoffset);
        g.height = (uint64_t)g.yoffset + rh > lh ? (int)(lh - (uint32_t)g.yoffset) : rh;
        done = rt_gpu(im, level, layer0, &g, dst, row, img, wb, hb, nz);
    }
    if (gpu) how = done ? "image (GPU-written)" : "storage (the GPU-written image could not be copied back)";
    if (!done && inside && t->mem) {   // from guest storage
        const uint8_t *mem = t->mem; uint8_t *part = NULL;
        if (t->pool && pool_sparse(t->pool)) {   // through the page table, unmapped pages as 0 (the range itself may be inaccessible)
            if ((part = malloc(t->L.size ? t->L.size : 1))) { nvn_sparse_copy(t->pool, part, (uint64_t)(uintptr_t)t->mem, t->L.size); mem = part; }
        }
        if (t->d.flags & (NVN_TEXTURE_FLAGS_LINEAR | NVN_TEXTURE_FLAGS_LINEAR_RENDER_TARGET)) {   // rows at the texture's pitch (level 0, as the uploads take it)
            size_t pitch = nvn_tex_linear_stride(&t->d, &t->L, lp);
            if (level == 0 && !is3d && pitch >= lp) {
                for (int z = 0; z < nz; z++) { uint64_t lo = (uint64_t)(layer0 + r->zoffset + z) * t->L.layer_size;
                    for (size_t y = 0; y < hb; y++) { uint64_t so = lo + (y0 + y) * pitch + x0; if (so + wb <= t->L.size) memcpy(dst + z * img + y * row, mem + so, wb); else memset(dst + z * img + y * row, 0, wb); } }
                done = 1;
            }
        } else if (mem) {   // block-linear: the whole level de-swizzled, then the region's rows copied
            uint8_t *lin = malloc(lp * lr * lz); done = lin != NULL;
            for (int z = 0; z < nz && lin; z++) {
                unsigned layer = is3d ? 0 : layer0 + (unsigned)r->zoffset + (unsigned)z;
                if ((is3d && z == 0) || !is3d) if (nvn_deswizzle(&t->d, level, layer, mem, lin, lp)) { done = 0; break; }
                const uint8_t *src = lin + (is3d ? (size_t)(r->zoffset + z) * lp * lr : 0);
                for (size_t y = 0; y < hb && y0 + y < lr; y++) memcpy(dst + z * img + y * row, src + (y0 + y) * lp + x0, wb);
            }
            free(lin);
        }
        free(part);
    }
    if (!done) memset(dst, 0, img * (size_t)(nz - 1) + row * (hb - 1) + wb);   // zeros rather than whatever dst held
    static _Atomic int nl; if (atomic_fetch_add(&nl, 1) < 8)
        VLOG("%sReadTexels: texture serial %llu %ux%ux%u target %d format %#x flags %#x level %u layer %u, region %d,%d,%d %dx%dx%d: read from its %s%s", done ? "" : "[RED] ",
             (unsigned long long)t->serial, t->d.width, t->d.height, t->d.depth, t->d.target, t->d.format, t->d.flags, level, layer0, r->xoffset, r->yoffset, r->zoffset, r->width, r->height, r->depth,
             done ? how : "nothing readable", done ? "" : ": zeros");
    if (im) vka_tex_drop(im);
}
