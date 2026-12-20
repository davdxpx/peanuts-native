#!/usr/bin/env python3
"""Every platform method and field an APK's code calls, against the Android SDK's own table of when each arrived (api-versions.xml): prints what is newer
than the app's minimum, and exits 1 when anything is. A release check: 0.1.1 and 0.1.2 closed on Android 13 because one call (Matcher.appendTail with a
StringBuilder, API 34) was newer than minSdk 33, and the compiler does not say so.
    check-min-api.py <apk> [<min sdk, default 33>]
Needs the SDK (ANDROID_HOME or ANDROID_SDK_ROOT): a platform's data/api-versions.xml and a build-tools dexdump, the newest of each.
The tool reads calls, not the version checks around them. GUARDED lists the newer calls the app makes on purpose behind an SDK_INT check: each is printed
as allowed and does not fail the check. The lint gate of packer/tests/test_android_api31.py (0 NewApi) is what proves each such call is behind its check."""
import subprocess, sys, re, tempfile, zipfile, os, glob
import xml.etree.ElementTree as ET
# (API level, the calling class or its inner classes, platform class, member): a call newer than the minimum that runs only behind an SDK_INT check.
# Keep it short: a new row needs the check in the code and a reason here.
GUARDED = [
    # Peanuts Local follows a room with NsdManager's service info callback from Android 14 on, and resolves it the old way below that
    # (RoomBrowser.found, follow and forget check SDK_INT >= 34; RoomBrowser$2 is the callback follow() makes)
    (34, 'dev/peanuts/local/RoomBrowser', 'android/net/nsd/NsdManager', 'registerServiceInfoCallback(Landroid/net/nsd/NsdServiceInfo;Ljava/util/concurrent/Executor;Landroid/net/nsd/NsdManager$ServiceInfoCallback;)V'),
    (34, 'dev/peanuts/local/RoomBrowser', 'android/net/nsd/NsdManager', 'unregisterServiceInfoCallback(Landroid/net/nsd/NsdManager$ServiceInfoCallback;)V'),
    (34, 'dev/peanuts/local/RoomBrowser', 'android/net/nsd/NsdServiceInfo', 'getHostAddresses()Ljava/util/List;'),
]
def guarded(k, users):
    """The GUARDED row that covers hit k (API, class, member) for every caller it has, or None"""
    for row in GUARDED:
        api, caller, cls, member = row
        if (api, cls, member) == k and users and all(u and (u == caller or u.startswith(caller + '$')) for u in users): return row
    return None
if len(sys.argv) < 2: sys.exit(__doc__)
apk, minsdk = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 33
SDK = os.environ.get('ANDROID_HOME') or os.environ.get('ANDROID_SDK_ROOT') or sys.exit('[RED] set ANDROID_HOME to the Android SDK')
def newest(pattern):
    found = sorted(glob.glob(os.path.join(SDK, pattern)), key=lambda p: [int(x) if x.isdigit() else 0 for x in re.split(r'[^0-9]+', p)])
    return found[-1] if found else sys.exit('[RED] not in the SDK: ' + pattern)
X = newest('platforms/android-*/data/api-versions.xml')
DEXDUMP = newest('build-tools/*/dexdump')
classes = {}
for c in ET.parse(X).getroot().iter('class'):
    cs = int(c.get('since', '1'))
    d = {'since': cs, 'supers': [e.get('name') for e in c if e.tag in ('extends', 'implements')], 'm': {}, 'f': {}}
    for e in c:
        if e.tag == 'method': d['m'][e.get('name')] = int(e.get('since', cs))
        elif e.tag == 'field': d['f'][e.get('name')] = int(e.get('since', cs))
    classes[c.get('name')] = d
def since(cls, kind, name, seen=None):
    """The lowest API level at which cls has this member, itself or inherited; None when unknown"""
    seen = seen or set()
    if cls in seen or cls not in classes: return None
    seen.add(cls); c = classes[cls]; best = None
    if name in c[kind]: best = max(c[kind][name], c['since'])
    for s in c['supers']:
        v = since(s, kind, name, seen)
        if v is not None:
            v = max(v, c['since'])
            best = v if best is None else min(best, v)
    return best
def dexdump(apk):
    """dexdump -d of each classes*.dex of the apk, one at a time; the script stops when there is none or dexdump fails (no output must not pass as
    "nothing newer")"""
    with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(apk) as z:
        dexes = sorted(n for n in z.namelist() if re.fullmatch(r'classes\d*\.dex', n))
        if not dexes: sys.exit('[RED] %s has no classes*.dex' % apk)
        for n in dexes:
            r = subprocess.run([DEXDUMP, '-d', z.extract(n, tmp)], capture_output=True, text=True, errors='replace')
            if r.returncode: sys.exit('[RED] dexdump failed on %s (exit code %d): %s' % (n, r.returncode, r.stderr.strip()[-500:]))
            yield r.stdout
hits = {}; cur = None; nref = 0
for out in dexdump(apk):
    for line in out.splitlines():
        m = re.match(r"\s+Class descriptor\s+:\s+'L([^;]+);'", line)
        if m: cur = m.group(1); continue
        m = re.search(r'(invoke-[a-z/-]+|[is](?:get|put)[a-z-]*) .*?, L((?:java|javax|android|dalvik|org/json|org/xml)[^;]*);\.([^:]+):(\S+)', line)
        if not m: continue
        op, cls, name, sig = m.groups(); nref += 1
        kind = 'm' if op.startswith('invoke') else 'f'
        key = name + sig if kind == 'm' else name
        if cls not in classes:
            hits.setdefault(('?', cls, key), set()).add(cur); continue
        s = since(cls, kind, key)
        if s is None: hits.setdefault(('?', cls, key), set()).add(cur)
        elif s > minsdk: hits.setdefault((s, cls, key), set()).add(cur)
print('%d platform references checked against API %d' % (nref, minsdk))
unknown = [k for k in hits if k[0] == '?']
allowed = {k: guarded(k, hits[k]) for k in hits if k[0] != '?'}
for k in sorted((k for k in hits if k[0] != '?'), key=lambda k: (-k[0], k[1])):
    print('API %d  %s.%s   used by %s%s' % (k[0], k[1], k[2], ', '.join(sorted(x for x in hits[k] if x)[:4]),
                                         '   (allowed: behind an SDK_INT check, GUARDED)' if allowed[k] else ''))
for row in GUARDED:
    if row[0] > minsdk and row not in allowed.values(): print('GUARDED row this APK does not use (remove it once the call is gone): API %d %s.%s' % (row[0], row[2], row[3]))
newer = [k for k in hits if k[0] != '?' and not allowed[k]]
print('%d references not in the table (hidden or desugared classes): %s' % (len(unknown), ', '.join(sorted({k[1] for k in unknown})[:12])))
for k in sorted(unknown, key=lambda k: k[1])[:25]: print('   ?  %s.%s   used by %s' % (k[1], k[2], ', '.join(sorted(x for x in hits[k] if x)[:2])))
if newer: sys.exit('[RED] %d platform reference(s) newer than API %d' % (len(newer), minsdk))
n = sum(map(bool, allowed.values()))
print('nothing newer than API %d' % minsdk + (' outside the %d guarded calls (GUARDED)' % n if n else ''))
