// OtherApp on the JVM (tests/test_other_app_job.py); prints "ok <n>" or throws
package dev.peanuts.build;

public final class OtherAppJvmTest {
    private static int n;

    private static void eq(Object want, Object got, String what) {
        n++;
        if (want == null ? got != null : !want.equals(got)) throw new AssertionError(what + ": want " + want + ", got " + got);
    }

    public static void main(String[] a) {
        String own = "dev.nxnative.android.peanuts";
        eq("dev.peanuts.android.test", OtherApp.owner("/storage/emulated/0/Android/data/dev.peanuts.android.test/files/packs/010061D00DB74000"), "a test app's pack");
        eq(true, OtherApp.foreign("/storage/emulated/0/Android/data/dev.peanuts.android.test/files/packs/010061D00DB74000", own), "the case of 2026-12-15");
        eq(false, OtherApp.foreign("/storage/emulated/0/Android/data/dev.nxnative.android.peanuts/files/packs/010061D00DB74000", own), "this app's own pack");
        eq(false, OtherApp.foreign("/storage/emulated/0/Rooms/Switch/Ori/010061D00DB74000/pack", own), "a pack in a build folder (no app's folder)");
        eq(false, OtherApp.foreign("/storage/6A11-00EE/Android/data/dev.nxnative.android.peanuts/files/packs/x", own), "this app's folder on an SD card");
        eq(true, OtherApp.foreign("/storage/6A11-00EE/Android/data/dev.nxnative.android.test.peanuts/files/packs/x", own), "the old test app's folder on an SD card");
        eq(null, OtherApp.owner(null), "no path");
        eq(null, OtherApp.owner("/storage/emulated/0/Android/data/"), "the data folder itself");
        System.out.println("ok " + n);
    }
}
