package dev.peanuts.display;

/** Pure policy for the running game's window, independent of saved or pending preferences. */
public final class RunningDisplayPolicy {
    private RunningDisplayPolicy() {}

    public static final class Mode {
        public final int id, width, height;
        public final float hz;
        public Mode(int id, int width, int height, float hz) {
            this.id = id; this.width = width; this.height = height; this.hz = hz;
        }
    }

    /** The rates of the second native status field's bits (hle_fpslock.c k_rates) */
    private static final int[] RATES = {15, 20, 30, 40, 45, 60};

    /**
     * The held cap: the fourth native status field (the frame limit), else the first (the cap) when an engine limiter of the game holds it (its bit in the second field:
     * Unreal's frame limit holds LEGO Horizon Adventures at 45 while the frame limit field stays 0). A zero configured game rate means unavailable state.
     */
    public static int effectiveCap(String status) {
        if (status == null) return 0;
        String[] fields = status.trim().split("\\s+");
        try {
            if (fields.length < 4 || Integer.parseInt(fields[2]) <= 0) return 0;
            int held = Integer.parseInt(fields[3]), cap = Integer.parseInt(fields[0]), rates = Integer.parseInt(fields[1]);
            if (held > 0) return held;
            for (int i = 0; i < RATES.length; i++) if (RATES[i] == cap && (rates & (1 << i)) != 0) return cap;
            return 0;
        }
        catch (NumberFormatException e) { return 0; }
    }

    /** hz is a whole multiple of fps (within 1 %) */
    static boolean evenFor(float hz, int fps) {
        if (fps <= 0) return false;
        float m = hz / fps;
        return m >= 0.99f && Math.abs(m - Math.round(m)) < 0.01f;
    }

    /**
     * The rate the game's frames come at: the held cap (effectiveCap), else the game's own (the third native status field, hle_nvn.c nvn_game_fps: 60, or 30 while
     * the game presents at interval 2). A cap that no limiter holds leaves the game at its own rate, so that counts then. 0: unknown
     */
    public static int contentRate(String status) {
        int cap = effectiveCap(status);
        if (cap > 0 || status == null) return cap;
        String[] fields = status.trim().split("\\s+");
        try { return fields.length >= 4 ? Math.max(0, Integer.parseInt(fields[2])) : 0; }
        catch (NumberFormatException e) { return 0; }
    }

    /**
     * A rate other than 30 (mode below) that does not fall on whole refreshes of the display's rate: the fastest mode at this resolution it does fall on, below maxHz
     * when that is set (0: none; RunningDisplayMode sets it when the display did not take the request, so the next slower even mode is asked). LEGO Horizon Adventures
     * at 45 on a 120 Hz panel showed its frames for 2 and 3 refreshes in turn (16.7 / 25 ms); 90 Hz shows each for 2. The window's frame rate vote
     * (ANativeWindow_setFrameRate 45) did not move the panel on a Lenovo tablet in its game mode. Rhythm Heaven Groove at its own 60 fps on that tablet at 90 Hz
     * alternated 1 and 2 refreshes (11.1 / 22.2 ms). The system's peak refresh rate is not a ceiling here: the tablet's com.zui.pp writes each app's request into it
     * (90 after a 45 fps game, 60 after a 60 Hz request) and keeps it per app, so a ceiling taken from it locked the next game of the app at that rate (LEGO at 45 on
     * 60 Hz, 2026-12-03). A request already made that the rate falls on stays (the display then runs it), so there is no back and forth; so does one a game's own rate
     * falling to 30 meets (a mode even for 60 is even for 30: a game that switches its interval 1 <-> 2 keeps the mode). Zero: no request.
     */
    public static int evenMode(int rate, int frameGenerationEnabled, int width, int height, float hz, int requested, float maxHz, Mode[] modes) {
        if (rate <= 0 || frameGenerationEnabled != 0) return 0;
        if (rate == 30) { for (Mode mode : modes) if (requested != 0 && mode.id == requested && evenFor(mode.hz, 60)) return requested; return 0; }
        int id = 0; float best = 0;
        for (Mode mode : modes)
            if (mode.width == width && mode.height == height && evenFor(mode.hz, rate) && (maxHz <= 0 || mode.hz < maxHz) && mode.hz > best) { best = mode.hz; id = mode.id; }
        if (id != 0 && id == requested) return id;   // this rule's own request, which the display now runs
        return evenFor(hz, rate) ? 0 : id;
    }

    /**
     * On a TV or monitor (Play on the TV, #358): a mode near 60 Hz when the display runs at a rate that is not a whole multiple of 60 (30 or 50 Hz, or 144),
     * at its own resolution when it has one, else the largest below it (a 4K TV behind an HDMI 1.4 adapter runs 4K at 30 Hz and 1080p at 60). A game's
     * 30 and 60 fps fall evenly on 60 and 120 Hz; on 30 or 50 Hz they judder. Zero: no request.
     */
    public static int tvMode(int width, int height, float hz, Mode[] modes) {
        if (evenFor60(hz)) return 0;
        int id = 0; long best = -1;
        for (Mode mode : modes) {
            if (Math.abs(mode.hz - 60f) >= 0.5f || mode.width > width || mode.height > height) continue;
            long pixels = (long) mode.width * mode.height;
            if (pixels > best) { best = pixels; id = mode.id; }
        }
        return id;
    }

    /** 60, 120, 180 or 240 Hz (59.94 counts): a game's 30 and 60 fps fall on whole refreshes */
    static boolean evenFor60(float hz) {
        float m = hz / 60f;
        return m >= 0.99f && Math.abs(m - Math.round(m)) < 0.01f;
    }

    /** Zero releases the request. Unknown frame-generation state must never restrict its output. */
    public static int mode(int cap, int frameGenerationEnabled, int width, int height, Mode[] modes) {
        if (cap != 30 || frameGenerationEnabled != 0) return 0;
        int id = 0; float distance = 0.5f;
        for (Mode mode : modes) {
            float delta = Math.abs(mode.hz - 60f);
            if (mode.width == width && mode.height == height && delta < distance) {
                id = mode.id; distance = delta;
            }
        }
        return id;
    }
}
