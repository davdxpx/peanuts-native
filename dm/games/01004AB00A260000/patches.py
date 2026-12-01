# DARK SOULS: REMASTERED (01004AB00A260000): the rewriter's patches of this game's own builds. dm/tools/patch_nso.py loads every profile's patches.py and applies those of a module's NSO build ID;
# CUTS, OBS and FRAME_STEP as described there ("Registered patches"). Patches of Nintendo SDK module builds are in dm/tools/sdk_patches.py
# PEANUTS begin: Android 60 / 30 fps FRAME_STEP stubs (host-paced 30 keeps 0x706fa4 at 60 to avoid double-sleeping)
from nso_asm import ADRP, B

# Dark Souls Remastered 1.0.3 (v196608) main: 60 / 30 fps (30 on the Switch). The game presents at interval 1; its render thread (HGCommandDispatcher, main+0x8a4b28) ends each
# frame in a CPU limiter, main+0x707090(this, fps): 1000 / fps ms less the time since its last call (nn::os::GetSystemTick), slept out when more than 2 ms are left; the main thread
# waits for the render thread. The 30 is a constant at the only call (main+0x706fa4). The game does not step by the time that passed: the main thread's frame update (main+0x6a337c, on
# the manager at GOT 0x2287be0) takes a fixed step, the float 1/30 at main+0x167a6ec loaded at main+0x667904, while rodata holds 1/60 at main+0x167a834. Climbing ladders still misplays
# at 60 (known with the community 60 fps cheat too). The limiter's frame-skip mode only starts above 36.4 ms a frame, so neither 30 nor 60 reaches it.
# The limiter stub uses 30 only when state +0 is 0 (Game owned); when host-paced (30 or 60) it keeps 60 so Acquire paces 30 fps without double-sleeping in main+0x707090.
# The step stub uses 1/60 when state +0 > 30 else 1/30 (0 / 30 -> 1/30, > 30 -> 1/60). x16, x17 and NZCV are dead at both sites.
def frame_step(ctx):
    here, emit, fs_site, fs_put, FS_STATE_OFF = ctx.here, ctx.emit, ctx.site, ctx.put, ctx.state
    fs_site(0x706fa4, 'e10f1f32'); fs_site(0x667904, '08ed46bd')
    def branch_target(off, word_60, word_30, why, zero_only=False):
        start = here()
        emit(ADRP(16, here(), FS_STATE_OFF))
        if zero_only:
            seq = (0xb9400210,   # ldr w16, [x16]       target fps (0.0 -> game owned 30, 30.0 / 60.0 -> host paces)
                   0x34000070,   # cbz w16, +3 (use_30)
                   word_60)
        else:
            seq = (0xb9400210,   # ldr w16, [x16]       target fps (float bits: 0.0 / 30.0 / 60.0)
                   0x52a83e11,   # mov w17, #0x41f00000 30.0
                   0x6b11021f,   # cmp w16, w17
                   0x5400006d,   # b.le +3 (use_30)
                   word_60)
        for w in seq:
            emit(w)
        emit(B(here(), off + 4))
        emit(word_30)
        emit(B(here(), off + 4))
        fs_put(off, [B(off, start)], why)
    branch_target(0x706fa4, 0x52800781, 0x321f0fe1, 'frame limiter target: w1 = 60 when host-paced else 30 (state page target fps)', zero_only=True)
    branch_target(0x667904, 0xbd483508, 0xbd46ed08, 'frame update step: s8 = 1/60 when target > 30 fps else 1/30 (state page target fps)')

FRAME_STEP = {'df3766a2bb651a3e822828abf10b6f7b': frame_step}
# PEANUTS end
